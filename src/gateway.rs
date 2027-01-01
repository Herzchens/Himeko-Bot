//! The connection to Discord: events in, answers out.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use himeko_core::address::reworded;
use himeko_core::policy::Actor;
use himeko_core::settings::Locale;
use serenity::all::{
    ChannelId, ClientBuilder, Command, CommandInteraction, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateAutocompleteResponse, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateMessage,
    EditInteractionResponse, EventHandler, GatewayIntents, Guild, GuildId, Interaction, Member,
    Message, MessageFlags, MessageId, Permissions, Ready, ResolvedOption, ResolvedTarget,
    ResolvedValue, ResumedEvent, RoleId, UnavailableGuild, User, UserId, VoiceState,
};
use serenity::async_trait;
use serenity::http::Http;
use songbird::SerenityInit as _;

use crate::app::App;
use crate::boards::{self, Pressed};
use crate::call::{Answer, Arg, Args, Call, Failure, Reply};
use crate::commands::reception::greet;
use crate::confirm::{Pending, Refused};
use crate::intelligence::instruction;
use crate::registry::{self, Spec};
use crate::speech::rooms::{Seat, Speech};

/// Discord waits three seconds for a first sign.
const PATIENCE: Duration = Duration::from_millis(1500);

struct Handler {
    app: Arc<App>,
    /// Work that needs the connection starts with the first one.
    working: AtomicBool,
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, context: Context, ready: Ready) {
        self.app.speech.attend(0, context.clone());
        if !self.working.swap(true, Ordering::Relaxed) {
            tokio::spawn(boards::watch(Arc::clone(&self.app), context.clone()));
            crate::bulletin::start(&self.app, context.clone());
        }
        match Command::set_global_commands(&context.http, registry::for_discord()).await {
            Ok(commands) => {
                tracing::info!(
                    guilds = ready.guilds.len(),
                    commands = commands.len(),
                    "connected"
                );
            }
            Err(error) => tracing::error!(%error, "cannot register the commands"),
        }
    }

    async fn resume(&self, _: Context, _: ResumedEvent) {
        tracing::info!("gateway session resumed");
    }

    async fn message(&self, context: Context, message: Message) {
        if let Some(server) = message.guild_id.filter(|_| !message.author.bot) {
            let (user, channel) = (message.author.id.get(), message.channel_id.get());
            self.app
                .bulletin
                .saw(user, server.get(), channel, crate::app::now());
        }
        self.learn_prefix(&context, &message).await;
        let speak = self.app.speech.hear(&self.app, &context, &message);
        let answer = self.app.intelligence.hear(&self.app, &context, &message);
        let (spoken, answered) = tokio::join!(speak, answer);
        if let Err(error) = spoken {
            tracing::warn!(%error, "cannot read a message aloud");
        }
        if let Err(error) = answered {
            tracing::warn!(%error, "cannot answer a message");
        }
    }

    async fn message_delete(
        &self,
        _: Context,
        channel: ChannelId,
        message: MessageId,
        _: Option<GuildId>,
    ) {
        let memory = &self.app.intelligence.memory;
        memory.unhear(channel.get(), message.get());
        self.drop_boards(vec![message.get()]).await;
    }

    async fn message_delete_bulk(
        &self,
        _: Context,
        channel: ChannelId,
        messages: Vec<MessageId>,
        _: Option<GuildId>,
    ) {
        for message in &messages {
            let memory = &self.app.intelligence.memory;
            memory.unhear(channel.get(), message.get());
        }
        let messages = messages.iter().map(|message| message.get()).collect();
        self.drop_boards(messages).await;
    }

    async fn guild_member_addition(&self, context: Context, member: Member) {
        let greeting = greet(
            &self.app,
            &context,
            member.guild_id,
            &member.user,
            member.display_name(),
            true,
        );
        if let Err(error) = greeting.await {
            tracing::warn!(%error, "cannot welcome somebody");
        }
    }

    async fn guild_member_removal(
        &self,
        context: Context,
        server: GuildId,
        user: User,
        member: Option<Member>,
    ) {
        let name = member
            .as_ref()
            .map_or_else(|| user.display_name(), Member::display_name);
        if let Err(error) = greet(&self.app, &context, server, &user, name, false).await {
            tracing::warn!(%error, "cannot say goodbye");
        }
    }

    async fn guild_create(&self, context: Context, guild: Guild, _: Option<bool>) {
        let speech = &self.app.speech;
        speech.attend(0, context);
        let (server, account) = (guild.id, 0);
        speech.come_back(&self.app, Seat { server, account }).await;
    }

    async fn guild_delete(&self, _: Context, server: UnavailableGuild, _: Option<Guild>) {
        // An outage of Discord looks the same, but passes.
        if !server.unavailable {
            self.app.speech.removed(&self.app, server.id, 0).await;
        }
    }

    async fn voice_state_update(&self, context: Context, _: Option<VoiceState>, new: VoiceState) {
        let me = context.cache.current_user().id;
        if let Some(server) = new.guild_id.filter(|_| new.user_id == me) {
            let (speech, account) = (&self.app.speech, 0);
            speech
                .moved(&self.app, Seat { server, account }, new.channel_id)
                .await;
        }
        if let Some(server) = new.guild_id {
            Speech::look_around(&self.app, server);
        }
    }

    async fn interaction_create(&self, context: Context, interaction: Interaction) {
        let result = match interaction {
            Interaction::Command(command) => self.command(context, &command).await,
            Interaction::Autocomplete(command) => self.complete(&context, &command).await,
            Interaction::Component(click) => self.click(context, &click).await,
            _ => Ok(()),
        };
        if let Err(error) = result {
            tracing::warn!(%error, "cannot answer an interaction");
        }
    }
}

/// A further bot account, which only sits in voice channels.
struct Helper {
    app: Arc<App>,
    account: u8,
}

#[serenity::async_trait]
impl EventHandler for Helper {
    async fn ready(&self, context: Context, ready: Ready) {
        self.app.speech.attend(self.account, context);
        // View channels, connect and speak.
        let invitation = format!(
            "https://discord.com/oauth2/authorize?client_id={}&scope=bot&permissions=3146752",
            ready.application.id
        );
        tracing::info!(
            instance = self.account,
            guilds = ready.guilds.len(),
            invitation,
            "instance connected"
        );
    }

    async fn guild_create(&self, context: Context, guild: Guild, _: Option<bool>) {
        let (speech, server, account) = (&self.app.speech, guild.id, self.account);
        speech.attend(account, context);
        speech.come_back(&self.app, Seat { server, account }).await;
    }

    async fn guild_delete(&self, _: Context, server: UnavailableGuild, _: Option<Guild>) {
        // An outage of Discord looks the same, but passes.
        if !server.unavailable {
            self.app
                .speech
                .removed(&self.app, server.id, self.account)
                .await;
        }
    }

    async fn voice_state_update(&self, context: Context, _: Option<VoiceState>, new: VoiceState) {
        let me = context.cache.current_user().id;
        if let Some(server) = new.guild_id.filter(|_| new.user_id == me) {
            let account = self.account;
            let speech = &self.app.speech;
            speech
                .moved(&self.app, Seat { server, account }, new.channel_id)
                .await;
        }
    }
}

/// Roles and permissions as Discord sent them with the event.
fn actor(user: &User, server: Option<GuildId>, member: Option<&Member>) -> Actor {
    let permissions = member
        .and_then(|member| member.permissions)
        .unwrap_or_default();
    Actor {
        user: user.id.get(),
        server: server.map(GuildId::get),
        roles: member
            .zip(server)
            .map(|(member, server)| roles(server, &member.roles))
            .unwrap_or_default(),
        manages_server: manages(permissions),
    }
}

/// Discord does not list @everyone, whose number is the server's.
pub fn roles(server: GuildId, listed: &[RoleId]) -> Vec<u64> {
    std::iter::once(server.get())
        .chain(listed.iter().map(|role| role.get()))
        .collect()
}

/// Whether a channel or thread is in a server. A stored number could be wrong.
pub fn has_channel(context: &Context, server: GuildId, channel: u64) -> bool {
    channel != 0
        && context.cache.guild(server).is_some_and(|guild| {
            guild.channels.contains_key(&channel.into())
                || guild.threads.iter().any(|thread| thread.id == channel)
        })
}

fn manages(permissions: Permissions) -> bool {
    permissions.intersects(Permissions::MANAGE_GUILD | Permissions::ADMINISTRATOR)
}

/// Whoever wrote a message.
pub fn author(context: &Context, message: &Message) -> Actor {
    let mut actor = actor(&message.author, message.guild_id, None);
    if let Some((server, member)) = message.guild_id.zip(message.member.as_ref()) {
        actor.roles = roles(server, &member.roles);
        actor.manages_server = context.cache.guild(server).is_some_and(|guild| {
            guild.owner_id == message.author.id
                || actor
                    .roles
                    .iter()
                    .filter_map(|role| guild.roles.get(&(*role).into()))
                    .any(|role| manages(role.permissions))
        });
    }
    actor
}

/// For a member who did not send the event, from what the cache knows.
pub fn actor_of(context: &Context, member: &Member) -> Actor {
    let permissions = context
        .cache
        .guild(member.guild_id)
        .map(|guild| {
            if guild.owner_id == member.user.id {
                Permissions::all()
            } else {
                guild.member_permissions(member)
            }
        })
        .unwrap_or_default();
    Actor {
        user: member.user.id.get(),
        server: Some(member.guild_id.get()),
        roles: roles(member.guild_id, &member.roles),
        manages_server: manages(permissions),
    }
}

/// A member and what they may do in a channel. In large servers the cache does
/// not know everybody, so Discord is asked for whoever is missing.
pub async fn member_in(
    context: &Context,
    server: GuildId,
    channel: ChannelId,
    user: UserId,
) -> Option<(Member, Permissions)> {
    let member = match server.member(context, user).await {
        Ok(member) => member,
        Err(error) => {
            tracing::debug!(%error, "cannot look up a member");
            return None;
        }
    };
    let guild = context.cache.guild(server)?;
    let permissions = guild.user_permissions_in(guild.channels.get(&channel)?, &member);
    Some((member, permissions))
}

/// The message that a clicked one answers, if whoever clicked wrote it.
async fn asked_by(context: &Context, click: &ComponentInteraction) -> Option<Message> {
    let mut question = match &click.message.referenced_message {
        Some(question) => (**question).clone(),
        None => {
            let id = click.message.message_reference.as_ref()?.message_id?;
            click
                .channel_id
                .message(&context.http, id)
                .await
                .inspect_err(|error| tracing::debug!(%error, "cannot read the question again"))
                .ok()?
        }
    };
    // Only messages that arrive as events say where they are.
    question.guild_id = click.guild_id;
    (question.author.id == click.user.id).then_some(question)
}

/// The language of a message with buttons. Discord's own may be another one than
/// the one the person writes in.
fn client_of(click: &ComponentInteraction) -> &str {
    let message = &click.message;
    let embeds = message.embeds.iter().flat_map(|embed| {
        [&embed.title, &embed.description]
            .into_iter()
            .flatten()
            .map(String::as_str)
    });
    if std::iter::once(message.content.as_str())
        .chain(embeds)
        .any(is_vietnamese)
    {
        "vi"
    } else {
        &click.locale
    }
}

fn is_vietnamese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ă' | 'đ' | 'ơ' | 'ư' | 'Đ') || ('\u{1ea0}'..='\u{1ef9}').contains(&c))
}

/// The language to answer somebody in.
pub async fn locale(
    app: &App,
    user: u64,
    server: Option<u64>,
    client: &str,
) -> Result<Locale, Failure> {
    let personal = app.user(user).await?.locale;
    let shared = match server {
        Some(server) => app.server(server).await?.locale,
        None => None,
    };
    Ok(Locale::choose(personal, shared, client))
}

struct From<'a> {
    user: &'a User,
    server: Option<GuildId>,
    member: Option<&'a Member>,
    channel: ChannelId,
    client: &'a str,
}

/// What a click changes.
enum Shown {
    /// The message with the button.
    Instead(Reply),
    /// The same, and something for whoever clicked.
    Both(Reply, &'static str),
    /// Nothing there, but there is something to say.
    Below(Reply),
    Nothing,
}

/// The same after Discord has or has not been told to wait.
struct Timed {
    shown: Shown,
    waits: bool,
}

/// Tells Discord in time that a click was noticed, whatever takes so long.
async fn in_time<T>(
    http: &Http,
    click: &ComponentInteraction,
    work: impl Future<Output = (Shown, T)>,
) -> serenity::Result<(Timed, T)> {
    let mut work = std::pin::pin!(work);
    tokio::select! {
        (shown, more) = &mut work => Ok((Timed { shown, waits: false }, more)),
        () = tokio::time::sleep(PATIENCE) => {
            click.create_response(http, CreateInteractionResponse::Acknowledge).await?;
            let (shown, more) = work.await;
            Ok((Timed { shown, waits: true }, more))
        }
    }
}

impl Timed {
    async fn reply(self, http: &Http, click: &ComponentInteraction) -> serenity::Result<()> {
        if let Shown::Both(reply, told) = self.shown {
            if self.waits {
                click.edit_response(http, edit(reply)).await?;
            } else {
                let response = CreateInteractionResponse::UpdateMessage(update(reply));
                click.create_response(http, response).await?;
            }
            let told = follow(Reply::text(told).private());
            return click.create_followup(http, told).await.map(drop);
        }
        match (self.shown, self.waits) {
            (Shown::Both(..), _) => Ok(()),
            (Shown::Instead(reply), true) => click.edit_response(http, edit(reply)).await.map(drop),
            (Shown::Below(reply), true) => {
                click.create_followup(http, follow(reply)).await.map(drop)
            }
            (Shown::Nothing, true) => Ok(()),
            (shown, false) => {
                let response = match shown {
                    Shown::Instead(reply) => {
                        CreateInteractionResponse::UpdateMessage(update(reply))
                    }
                    Shown::Below(reply) => first(reply),
                    Shown::Nothing | Shown::Both(..) => CreateInteractionResponse::Acknowledge,
                };
                click.create_response(http, response).await
            }
        }
    }
}

impl Handler {
    /// A poll or a giveaway whose message was deleted is over.
    async fn drop_boards(&self, messages: Vec<u64>) {
        match self.app.store.drop_activities(messages).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "boards ended because their messages were deleted"),
            Err(error) => tracing::warn!(%error, "cannot end a deleted board"),
        }
    }

    /// A bot's reply shows which prefix it listens to.
    async fn learn_prefix(&self, context: &Context, message: &Message) {
        let Some(server) = message.guild_id.map(GuildId::get) else {
            return;
        };
        let bot = message.author.id.get();
        // What Himeko says herself is no answer to other bots' commands.
        if bot == context.cache.current_user().id.get() {
            return;
        }
        if let Some(prefix) = self.app.speech.learn(server, message) {
            match self
                .app
                .store
                .add_prefix(server, bot, prefix.clone(), true)
                .await
            {
                Ok(_) => self.app.speech.know_prefix(server, prefix),
                Err(error) => tracing::warn!(%error, "cannot remember a prefix"),
            }
        }
    }

    async fn call(
        &self,
        context: Context,
        from: From<'_>,
        args: Args,
        confirmed: bool,
    ) -> Result<Call, Failure> {
        let actor = actor(from.user, from.server, from.member);
        let locale = locale(&self.app, actor.user, actor.server, from.client).await?;
        Ok(Call {
            address: instruction::address_of(actor.user),
            app: Arc::clone(&self.app),
            context,
            actor,
            user: from.user.clone(),
            channel: from.channel,
            locale,
            args,
            confirmed,
        })
    }

    async fn command(
        &self,
        context: Context,
        command: &CommandInteraction,
    ) -> serenity::Result<()> {
        let (path, args) = match command.data.target() {
            Some(ResolvedTarget::Message(message)) => {
                let path = registry::find_menu(&command.data.name)
                    .map(|spec| spec.path)
                    .unwrap_or_default();
                (
                    path.to_owned(),
                    Args::from([(
                        "message".to_owned(),
                        Arg::Message(Box::new(message.clone())),
                    )]),
                )
            }
            _ => parse(&command.data.name, command.data.options()),
        };
        let http = Arc::clone(&context.http);
        let fallback = Locale::choose(None, None, &command.locale);
        let from = From {
            user: &command.user,
            server: command.guild_id,
            member: command.member.as_deref(),
            channel: command.channel_id,
            client: &command.locale,
        };
        let Some(spec) = registry::find(&path) else {
            let gone = fallback.pick("Lệnh này không còn nữa.", "This command no longer exists.");
            return command
                .create_response(&http, first(Reply::text(gone).private()))
                .await;
        };
        let hidden = is_hidden(spec, &args);
        let mut running = std::pin::pin!(async {
            match self.call(context, from, args, false).await {
                Ok(call) => (answer(spec, &call).await, call.locale),
                Err(error) => (failed(&path, error, fallback), fallback),
            }
        });
        let reply = tokio::select! {
            (reply, _) = &mut running => reply,
            () = tokio::time::sleep(PATIENCE) => {
                let waiting = CreateInteractionResponseMessage::new().ephemeral(hidden);
                command.create_response(&http, CreateInteractionResponse::Defer(waiting)).await?;
                let (reply, locale) = running.await;
                if reply.content.is_empty() && reply.embeds.is_empty() && reply.files.is_empty() {
                    let done = locale.pick("Xong.", "Done.");
                    return command.edit_response(&http, EditInteractionResponse::new().content(done)).await.map(drop);
                }
                if reply.private && !hidden {
                    // Everybody saw the question, but the answer is not for them.
                    let done = locale.pick("Mình trả lời riêng cho bạn nhé.", "I answered you in private.");
                    command.edit_response(&http, EditInteractionResponse::new().content(done)).await?;
                    return command.create_followup(&http, follow(reply)).await.map(drop);
                }
                return command.edit_response(&http, edit(reply)).await.map(drop);
            }
        };
        command.create_response(&http, first(reply)).await
    }

    async fn complete(
        &self,
        context: &Context,
        command: &CommandInteraction,
    ) -> serenity::Result<()> {
        let Some(focused) = command.data.autocomplete() else {
            return Ok(());
        };
        let (path, _) = parse(&command.data.name, command.data.options());
        let option = registry::find(&path).and_then(|spec| {
            spec.options
                .iter()
                .find(|option| option.name == focused.name)
        });
        let typed = focused.value.to_lowercase();
        let mut found = option
            .and_then(|option| option.suggest)
            .map(|suggest| suggest(&self.app, &typed))
            .unwrap_or_default();
        found.truncate(25);
        let response = found
            .into_iter()
            .fold(CreateAutocompleteResponse::new(), |response, value| {
                response.add_string_choice(crate::call::shorten(&value, 100), value)
            });
        command
            .create_response(
                &context.http,
                CreateInteractionResponse::Autocomplete(response),
            )
            .await
    }

    /// A click on a poll, a match or the like.
    async fn press(&self, context: &Context, click: &ComponentInteraction) -> serenity::Result<()> {
        let http = &context.http;
        if click.data.custom_id.starts_with("terms:") {
            return self.press_terms(context, click).await;
        }
        let (shown, burst) = in_time(http, click, self.pressed(click)).await?;
        shown.reply(http, click).await?;
        if burst {
            boards::catch_up(&self.app, context, &click.data.custom_id).await;
        }
        Ok(())
    }

    /// What a click leads to, and whether it was on a board.
    async fn pressed(&self, click: &ComponentInteraction) -> (Shown, bool) {
        let actor = actor(&click.user, click.guild_id, click.member.as_ref());
        let locale = locale(&self.app, actor.user, actor.server, client_of(click))
            .await
            .unwrap_or_else(|_| Locale::choose(None, None, client_of(click)));
        let values = match &click.data.kind {
            ComponentInteractionDataKind::StringSelect { values } => values.clone(),
            _ => Vec::new(),
        };
        let id = &click.data.custom_id;
        match crate::intelligence::notice::press(&self.app, actor.user, locale, id).await {
            Ok(None) => {}
            Ok(Some(reply)) => return (Shown::Instead(reply), false),
            Err(error) => return (Shown::Below(failed(id, error, locale)), false),
        }
        match crate::bulletin::delivery::press(&self.app, &actor, locale, id).await {
            Ok(None) => {}
            Ok(Some(reply)) => return (Shown::Below(reply), false),
            Err(error) => return (Shown::Below(failed(id, error, locale)), false),
        }
        match boards::press(&self.app, &actor, locale, id, values).await {
            Ok(Some(Pressed::Shows(reply, None))) => (Shown::Instead(reply), true),
            Ok(Some(Pressed::Shows(reply, Some(told)))) => (Shown::Both(reply, told), true),
            Ok(Some(Pressed::Same)) => (Shown::Nothing, false),
            Ok(Some(Pressed::Refused(why))) => (Shown::Below(Reply::text(why).private()), false),
            // Of an older version, for example.
            Ok(None) => {
                let gone = locale.pick(
                    "Nút này không còn dùng được nữa.",
                    "This button no longer works.",
                );
                (Shown::Below(Reply::text(gone).private()), false)
            }
            Err(error) => (Shown::Below(failed(id, error, locale)), false),
        }
    }

    /// Changes the message with the terms if it is theirs, and answers the
    /// question that brought them up.
    async fn press_terms(
        &self,
        context: &Context,
        click: &ComponentInteraction,
    ) -> serenity::Result<()> {
        let actor = actor(&click.user, click.guild_id, click.member.as_ref());
        let work = async {
            let locale = locale(&self.app, actor.user, actor.server, client_of(click))
                .await
                .unwrap_or_else(|_| Locale::choose(None, None, client_of(click)));
            let id = &click.data.custom_id;
            let question = asked_by(context, click).await;
            let waiting = question.is_some();
            let terms = crate::intelligence::terms::press;
            let pressed = match terms(&self.app, actor.user, locale, id, waiting).await {
                Ok(None) => return (Shown::Nothing, None),
                Ok(Some(pressed)) => pressed,
                Err(error) => return (Shown::Below(failed(id, error, locale)), None),
            };
            let hidden = click
                .message
                .flags
                .is_some_and(|flags| flags.contains(MessageFlags::EPHEMERAL));
            let shown = if pressed.accepted && waiting && !hidden {
                // The terms make room for the answer.
                Shown::Nothing
            } else if hidden || waiting {
                let mut reply = pressed.reply;
                reply.private = hidden;
                Shown::Instead(reply)
            } else {
                // Somebody else's: the buttons stay for whoever asked.
                Shown::Below(pressed.reply)
            };
            (shown, question.filter(|_| pressed.accepted))
        };
        let (shown, question) = in_time(&context.http, click, work).await?;
        shown.reply(&context.http, click).await?;
        if question.is_some()
            && let Err(error) = click.delete_response(&context.http).await
        {
            tracing::debug!(%error, "cannot take the accepted terms away");
        }
        if let Some(question) = question
            && let Err(error) = self
                .app
                .intelligence
                .hear_from(&self.app, context, &question, actor)
                .await
        {
            tracing::warn!(%error, "cannot answer after the terms were accepted");
        }
        Ok(())
    }

    async fn click(&self, context: Context, click: &ComponentInteraction) -> serenity::Result<()> {
        let http = Arc::clone(&context.http);
        let mut parts = click.data.custom_id.splitn(3, ':');
        if parts.next() != Some("confirm") {
            return self.press(&context, click).await;
        }
        let action = parts.next().unwrap_or_default();
        let key = parts
            .next()
            .and_then(|key| u128::from_str_radix(key, 16).ok())
            .unwrap_or_default();
        let (user, server) = (click.user.id.get(), click.guild_id.map(GuildId::get));
        let fallback = locale(&self.app, user, server, client_of(click))
            .await
            .unwrap_or_else(|_| Locale::choose(None, None, client_of(click)));
        let pending = match self
            .app
            .confirmations
            .take(key, user, server, click.channel_id.get())
        {
            Ok(pending) => pending,
            Err(Refused::NotYours) => {
                let text = fallback.pick(
                    "Chỉ người yêu cầu mới xác nhận được.",
                    "Only the person who asked can confirm this.",
                );
                return click
                    .create_response(&http, first(Reply::text(text).private()))
                    .await;
            }
            // The second half of a double click. The first one is at work.
            Err(Refused::Used) => {
                return click
                    .create_response(&http, CreateInteractionResponse::Acknowledge)
                    .await;
            }
            Err(Refused::Gone) => {
                let text = fallback.pick(
                    "Yêu cầu này đã hết hạn hoặc đã dùng rồi. Bạn nhắn lại cho mình nhé.",
                    "This request has expired or was used already. Please ask me again.",
                );
                let text = match instruction::address_of(user) {
                    Some(pair) if fallback == Locale::Vi => reworded(text, pair),
                    _ => text.to_owned(),
                };
                return click
                    .create_response(
                        &http,
                        CreateInteractionResponse::UpdateMessage(update(Reply::text(text))),
                    )
                    .await;
            }
        };
        if action == "show" {
            return self.reveal(context, click, pending, fallback).await;
        }
        if action != "yes" {
            let text = fallback.pick("Đã hủy.", "Cancelled.");
            return click
                .create_response(
                    &http,
                    CreateInteractionResponse::UpdateMessage(update(Reply::text(text))),
                )
                .await;
        }
        // The buttons go first, so that nobody waits in front of a dead one.
        let text = fallback.pick("Đang làm…", "Working on it…");
        click
            .create_response(
                &http,
                CreateInteractionResponse::UpdateMessage(update(Reply::text(text))),
            )
            .await?;
        let from = From {
            user: &click.user,
            server: click.guild_id,
            member: click.member.as_ref(),
            channel: click.channel_id,
            client: client_of(click),
        };
        let reply = match (
            registry::find(pending.path),
            self.call(context, from, pending.args, true).await,
        ) {
            (Some(spec), Ok(call)) => answer(spec, &call).await,
            (_, Err(error)) => failed(pending.path, error, fallback),
            (None, _) => Reply::default(),
        };
        let seen_by_all = !click
            .message
            .flags
            .is_some_and(|flags| flags.contains(MessageFlags::EPHEMERAL));
        if reply.private && seen_by_all {
            // The question was public, but its answer is not.
            let done = fallback.pick("Xong.", "Done.");
            click
                .edit_response(
                    &http,
                    EditInteractionResponse::new()
                        .content(done)
                        .components(Vec::new()),
                )
                .await?;
            return click.create_followup(&http, follow(reply)).await.map(drop);
        }
        click.edit_response(&http, edit(reply)).await.map(drop)
    }
}

impl Handler {
    /// Shows whoever asked, and nobody else, what they are about to confirm.
    async fn reveal(
        &self,
        context: Context,
        click: &ComponentInteraction,
        pending: Pending,
        fallback: Locale,
    ) -> serenity::Result<()> {
        let http = Arc::clone(&context.http);
        let text = fallback.pick(
            "Xem ngay bên dưới và bấm **Xác nhận** nhé (chỉ bạn thấy).",
            "Look right below and press **Confirm** (only you see it).",
        );
        click
            .create_response(
                &http,
                CreateInteractionResponse::UpdateMessage(update(Reply::text(text))),
            )
            .await?;
        let from = From {
            user: &click.user,
            server: click.guild_id,
            member: click.member.as_ref(),
            channel: click.channel_id,
            client: client_of(click),
        };
        let reply = match (
            registry::find(pending.path),
            self.call(context, from, pending.args, false).await,
        ) {
            (Some(spec), Ok(call)) => registry::ask(spec, &call),
            (_, Err(error)) => failed(pending.path, error, fallback),
            (None, _) => return Ok(()),
        };
        click
            .create_followup(&http, follow(reply.private()))
            .await
            .map(drop)
    }
}

/// Whether Discord may show only the caller that an answer is on its way.
/// The answer that follows is seen by the same people.
fn is_hidden(spec: &Spec, args: &Args) -> bool {
    spec.private || matches!(args.get("private"), Some(Arg::Boolean(true)))
}

/// Runs a command and turns a failure into something to read.
async fn answer(spec: &'static Spec, call: &Call) -> Reply {
    let result: Answer = match registry::check(spec, call) {
        Ok(()) => registry::run(spec, call).await,
        Err(why) => Err(Failure::refuse(why)),
    };
    match result {
        Ok(mut reply) => {
            reply.private |= spec.private;
            reply
        }
        Err(error) => failed(spec.path, error, call.locale),
    }
}

fn failed(path: &str, error: Failure, locale: Locale) -> Reply {
    if !error.is_refusal() {
        tracing::error!(command = path, %error, "a command failed");
    }
    error.reply(locale).private()
}

/// The path of the subcommand that was used and its arguments.
fn parse(name: &str, options: Vec<ResolvedOption<'_>>) -> (String, Args) {
    let mut path = name.to_owned();
    let mut args = Args::new();
    for option in options {
        let value = match option.value {
            ResolvedValue::SubCommand(inner) => {
                let (_, inner) = parse("", inner);
                path = format!("{name} {}", option.name);
                args.extend(inner);
                continue;
            }
            ResolvedValue::String(text) => Arg::Text(text.to_owned()),
            ResolvedValue::Integer(number) => Arg::Integer(number),
            ResolvedValue::Boolean(yes) => Arg::Boolean(yes),
            ResolvedValue::User(user, _) => Arg::User(user.id.get()),
            ResolvedValue::Role(role) => Arg::Role(role.id.get()),
            ResolvedValue::Channel(channel) => Arg::Channel(channel.id.get()),
            ResolvedValue::Attachment(file) => Arg::File(Box::new(file.clone())),
            _ => continue,
        };
        args.insert(option.name.to_owned(), value);
    }
    (path, args)
}

fn update(reply: Reply) -> CreateInteractionResponseMessage {
    let allowed = reply.allowed();
    CreateInteractionResponseMessage::new()
        .content(crate::call::shorten(&reply.content, 2000))
        .embeds(reply.embeds)
        .components(reply.rows)
        .files(reply.files)
        .allowed_mentions(allowed)
        .ephemeral(reply.private)
}

fn follow(reply: Reply) -> CreateInteractionResponseFollowup {
    let allowed = reply.allowed();
    CreateInteractionResponseFollowup::new()
        .content(crate::call::shorten(&reply.content, 2000))
        .embeds(reply.embeds)
        .components(reply.rows)
        .files(reply.files)
        .allowed_mentions(allowed)
        .ephemeral(reply.private)
}

/// An ordinary message, which everybody in the channel sees.
pub fn message(reply: Reply) -> CreateMessage {
    let allowed = reply.allowed().replied_user(true);
    CreateMessage::new()
        .content(crate::call::shorten(&reply.content, 2000))
        .embeds(reply.embeds)
        .components(reply.rows)
        .files(reply.files)
        .allowed_mentions(allowed)
}

pub fn first(reply: Reply) -> CreateInteractionResponse {
    CreateInteractionResponse::Message(update(reply))
}

pub fn edit(reply: Reply) -> EditInteractionResponse {
    let allowed = reply.allowed();
    let mut edit = EditInteractionResponse::new()
        .content(crate::call::shorten(&reply.content, 2000))
        .embeds(reply.embeds)
        .components(reply.rows)
        .allowed_mentions(allowed);
    for file in reply.files {
        edit = edit.new_attachment(file);
    }
    edit
}

/// Runs until the process is asked to stop or the connection fails for good.
pub async fn run(app: Arc<App>) -> serenity::Result<()> {
    run_with(app, Http::new).await
}

fn cache_settings() -> serenity::cache::Settings {
    let mut cache = serenity::cache::Settings::default();
    cache.max_messages = 0;
    cache
}

/// The same with another way to reach Discord, for tests.
pub async fn run_with(app: Arc<App>, http: impl Fn(&str) -> Http) -> serenity::Result<()> {
    let config = app.config.get();
    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::DIRECT_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT;
    let mut client = ClientBuilder::new_with_http(http(config.bot.token.expose()), intents)
        .cache_settings(cache_settings())
        .event_handler(Handler {
            app: Arc::clone(&app),
            working: AtomicBool::new(false),
        })
        .register_songbird()
        .await?;
    let shards = Arc::clone(&client.shard_manager);
    let _ = app.shards.set(Arc::clone(&shards));
    let _ = app.cache.set(Arc::clone(&client.cache));
    let mut helpers = Vec::new();
    for (account, token) in config.bot.helpers() {
        let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;
        let helper = ClientBuilder::new_with_http(http(token.expose()), intents)
            .cache_settings(cache_settings())
            .event_handler(Helper {
                app: Arc::clone(&app),
                account,
            })
            .register_songbird()
            .await;
        // One that fails does not keep the others from working.
        match helper {
            Ok(mut helper) => {
                helpers.push(Arc::clone(&helper.shard_manager));
                tokio::spawn(async move {
                    if let Err(error) = helper.start_autosharded().await {
                        tracing::error!(instance = account, %error, "an instance stopped");
                    }
                });
            }
            Err(error) => tracing::error!(instance = account, %error, "cannot start an instance"),
        }
    }
    tokio::spawn(async move {
        stop_requested().await;
        tracing::info!("stopping");
        shards.shutdown_all().await;
    });
    let result = client.start_autosharded().await;
    // First the connections: an instance that still listened would take this
    // for being sent away and forget where to return to.
    for helper in helpers {
        helper.shutdown_all().await;
    }
    for (seat, room) in app.speech.rooms() {
        room.session.close();
        if let Some(context) = app.speech.context(seat.account)
            && let Some(songbird) = songbird::get(&context).await
        {
            let _ = songbird.remove(seat.server).await;
        }
    }
    result
}

/// Copies the database from time to time, for as long as the bot runs.
pub async fn keep_backups(app: Arc<App>) {
    let storage = app.config.get().storage.clone();
    let mut every =
        tokio::time::interval(Duration::from_secs(u64::from(storage.every_hours) * 3600));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let stamp = crate::time::stamp(crate::app::now());
        match app
            .store
            .back_up(storage.backups.clone(), stamp, storage.keep)
            .await
        {
            Ok(path) => tracing::info!(path = %path.display(), "database backed up and checked"),
            Err(error) => tracing::error!(%error, "cannot back up the database"),
        }
    }
}

async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => return,
                _ = tokio::signal::ctrl_c() => return,
            }
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_question_is_hidden_while_it_waits() {
        let ask = registry::find("ask").unwrap();
        let args = |private| Args::from([("private".to_owned(), Arg::Boolean(private))]);
        assert!(is_hidden(ask, &args(true)));
        assert!(!is_hidden(ask, &args(false)) && !is_hidden(ask, &Args::new()));
        assert!(is_hidden(registry::find("whisper").unwrap(), &Args::new()));
    }
}
