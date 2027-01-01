//! Every command, once.
//!
//! Slash commands, confirmations and the model's tools are all made from this
//! table and run through [`run`], so none of them can skip a check.

use std::pin::Pin;

use himeko_core::policy::{Decision, Feature, Level, Request, Scope};
use himeko_core::settings::Locale;
use serenity::all::{
    ButtonStyle, CommandOptionType, CommandType, CreateActionRow, CreateButton, CreateCommand,
    CreateCommandOption, InstallationContext, InteractionContext,
};

use crate::app::App;
use crate::call::{Answer, Arg, Args, Call, Failure, Reply};
use crate::commands;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// With the longest length.
    Text(u16),
    /// With both bounds.
    Integer(i64, i64),
    Boolean,
    User,
    Role,
    Channel,
    File,
    /// Chosen from the menu of a message.
    Message,
}

/// Value, Vietnamese and English.
pub type Choice = (&'static str, &'static str, &'static str);

#[derive(Clone, Copy)]
pub struct Opt {
    pub name: &'static str,
    pub vi: &'static str,
    pub en: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub choices: &'static [Choice],
    pub suggest: Option<fn(&App, &str) -> Vec<String>>,
}

impl Opt {
    pub const fn new(name: &'static str, kind: Kind, vi: &'static str, en: &'static str) -> Self {
        Self {
            name,
            vi,
            en,
            kind,
            required: false,
            choices: &[],
            suggest: None,
        }
    }

    #[must_use]
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    #[must_use]
    pub const fn choices(mut self, choices: &'static [Choice]) -> Self {
        self.choices = choices;
        self
    }

    #[must_use]
    pub const fn suggest(mut self, suggest: fn(&App, &str) -> Vec<String>) -> Self {
        self.suggest = Some(suggest);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Reads,
    /// The model has to have it confirmed.
    Changes,
    /// Everybody has to confirm it.
    Destroys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Anywhere,
    Server,
}

pub type Running<'a> = Pin<Box<dyn Future<Output = Answer> + Send + 'a>>;

#[derive(Clone, Copy)]
pub struct Spec {
    /// `ping`, or `access allow` for a subcommand.
    pub path: &'static str,
    pub feature: Feature,
    pub level: Level,
    pub effect: Effect,
    pub place: Place,
    /// Whether the answer is for the caller only, also while it is awaited.
    pub private: bool,
    /// Whether the model may be offered it.
    pub tool: bool,
    /// Offered in the menu of messages, not as a slash command.
    pub menu: bool,
    pub vi: &'static str,
    pub en: &'static str,
    pub options: &'static [Opt],
    pub run: for<'a> fn(&'a Call) -> Running<'a>,
}

impl Spec {
    pub const fn new(
        path: &'static str,
        feature: Feature,
        vi: &'static str,
        en: &'static str,
        run: for<'a> fn(&'a Call) -> Running<'a>,
    ) -> Self {
        Self {
            path,
            feature,
            level: Level::Everyone,
            effect: Effect::Reads,
            place: Place::Anywhere,
            private: false,
            tool: true,
            menu: false,
            vi,
            en,
            options: &[],
            run,
        }
    }

    #[must_use]
    pub const fn options(mut self, options: &'static [Opt]) -> Self {
        self.options = options;
        self
    }

    #[must_use]
    pub const fn changes(mut self) -> Self {
        self.effect = Effect::Changes;
        self
    }

    #[must_use]
    pub const fn destroys(mut self) -> Self {
        self.effect = Effect::Destroys;
        self
    }

    #[must_use]
    pub const fn in_server(mut self) -> Self {
        self.place = Place::Server;
        self
    }

    #[must_use]
    pub const fn private(mut self) -> Self {
        self.private = true;
        self
    }

    /// Never offered to the model.
    #[must_use]
    pub const fn by_hand(mut self) -> Self {
        self.tool = false;
        self
    }

    /// The texts are its names there.
    #[must_use]
    pub const fn menu(mut self) -> Self {
        self.menu = true;
        self.tool = false;
        self
    }

    /// For those who manage the server.
    #[must_use]
    pub const fn managers(mut self) -> Self {
        self.level = Level::ServerManager;
        self.place = Place::Server;
        self
    }

    /// For the bot owner, and never for the model.
    #[must_use]
    pub const fn owner(mut self) -> Self {
        self.level = Level::BotOwner;
        self.tool = false;
        self.private = true;
        self
    }

    fn root(&self) -> &'static str {
        self.path.split(' ').next().unwrap_or(self.path)
    }

    pub fn request(&self) -> Request<'static> {
        Request {
            feature: self.feature,
            command: self.path,
            level: self.level,
        }
    }
}

pub fn all() -> impl Iterator<Item = &'static Spec> {
    commands::ALL.iter().copied().flatten()
}

pub fn find(path: &str) -> Option<&'static Spec> {
    all().find(|spec| spec.path == path)
}

/// The command that somebody typed by its name, such as "bantts @Bình cho mẹ".
/// It needs no model, which takes seconds to find out the same.
pub fn typed(message: &str) -> Option<(&'static Spec, Args)> {
    const AROUND: &[&str] = &[
        "himeko", "ơi", "cho", "giùm", "dùm", "giúp", "hộ", "với", "đi", "nhé", "nha", "nhá",
        "nào", "ạ", "cái", "lại", "luôn", "mẹ", "con", "em", "anh", "chị", "mình", "tao", "tôi",
        "tui", "tớ", "t", "bạn", "please", "pls", "for", "me",
    ];
    let around = |word: &&str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        word.is_empty() || AROUND.contains(&word.to_lowercase().as_str())
    };
    let named = |text: &&str| !text.starts_with('<');
    let words: Vec<&str> = message
        .split_whitespace()
        .skip_while(|word| named(word) && around(word))
        .collect();
    let (spec, rest) = all()
        // What only the person may read is not shown in a channel.
        .filter(|spec| spec.tool && !spec.menu && (!spec.private || spec.effect != Effect::Reads))
        .filter_map(|spec| {
            let path: Vec<&str> = spec.path.split(' ').collect();
            let (said, rest) = words.split_at_checked(path.len())?;
            let same = said
                .iter()
                .zip(&path)
                .enumerate()
                .all(|(at, (said, name))| {
                    let said = if at == 0 {
                        said.strip_prefix('/').unwrap_or(said)
                    } else {
                        said
                    };
                    said.trim_end_matches(['!', '.', ','])
                        .eq_ignore_ascii_case(name)
                });
            same.then_some((spec, rest, path.len()))
        })
        .max_by_key(|(.., length)| *length)
        .map(|(spec, rest, _)| (spec, rest))?;
    let mut args = Args::new();
    for word in rest {
        if named(word) {
            if around(word) {
                continue;
            }
            return None;
        }
        let inner = word
            .trim_end_matches(['!', '.', ',', '?'])
            .strip_prefix('<')?
            .strip_suffix('>')?;
        let (kind, arg): (Kind, fn(u64) -> Arg) = if inner.starts_with("@&") {
            (Kind::Role, Arg::Role)
        } else if inner.starts_with('@') {
            (Kind::User, Arg::User)
        } else if inner.starts_with('#') {
            (Kind::Channel, Arg::Channel)
        } else {
            return None;
        };
        let id = inner
            .trim_start_matches(['@', '&', '#', '!'])
            .parse()
            .ok()?;
        let option = spec
            .options
            .iter()
            .find(|option| option.kind == kind && !args.contains_key(option.name))?;
        args.insert(option.name.to_owned(), arg(id));
    }
    spec.options
        .iter()
        .all(|option| !option.required || args.contains_key(option.name))
        .then_some((spec, args))
}

/// The command behind an entry in the menu of messages.
pub fn find_menu(name: &str) -> Option<&'static Spec> {
    all().find(|spec| spec.menu && spec.en == name)
}

/// Checks everything that has to hold, and then runs the command.
pub async fn run(spec: &'static Spec, call: &Call) -> Answer {
    allowed(spec, call).await?;
    if spec.effect == Effect::Destroys && !call.confirmed {
        return Ok(ask(spec, call));
    }
    let answer = (spec.run)(call).await;
    if answer.is_ok() && changes_access(spec) {
        tracing::info!(
            target: crate::logging::EVENTS,
            command = spec.path,
            by = call.actor.user,
            server = call.actor.server,
            with = given(&call.args),
            "access or settings of the bot were changed"
        );
    }
    answer
}

/// Whether the owner wants to know that somebody used it.
fn changes_access(spec: &Spec) -> bool {
    let root = spec.path.split(' ').next().unwrap_or(spec.path);
    spec.effect != Effect::Reads
        && matches!(
            root,
            "access"
                | "add"
                | "remove"
                | "mode"
                | "banai"
                | "unbanai"
                | "bantts"
                | "unbantts"
                | "pardon"
                | "reload"
                | "settings"
        )
}

/// The arguments without anything people wrote: IDs, choices and numbers.
fn given(args: &crate::call::Args) -> String {
    let shown = args.iter().filter_map(|(name, arg)| {
        let value = match arg {
            Arg::Integer(value) => value.to_string(),
            Arg::Boolean(value) => value.to_string(),
            Arg::User(id) => format!("user {id}"),
            Arg::Role(id) => format!("role {id}"),
            Arg::Channel(id) => format!("channel {id}"),
            // Choices are short words of the bot, but only a check could tell.
            Arg::Text(value) if value.len() <= 20 && !value.contains(char::is_whitespace) => {
                value.clone()
            }
            Arg::Text(_) | Arg::File(_) | Arg::Message(_) => return None,
        };
        Some(format!("{name}={value}"))
    });
    shown.collect::<Vec<_>>().join(", ")
}

/// Whether the caller may use the command here and now.
pub async fn allowed(spec: &Spec, call: &Call) -> Result<(), Failure> {
    if spec.place == Place::Server {
        call.server()?;
    }
    let decision = call.app.policy.get().check(&call.actor, &spec.request());
    // Whoever closes speech must still be able to silence her and send her away.
    let stops = matches!(spec.path, "leave" | "shutup" | "shut")
        && call
            .actor
            .server
            .is_some_and(|server| call.app.speech.is_in(server.into()));
    let closed = matches!(decision, Decision::NotWhitelisted(_));
    if !decision.is_allowed() && !(stops && closed) {
        let owner = call.app.config.get().bot.owner_id;
        return Err(Failure::refuse(refusal(&decision, call.locale, owner)));
    }
    if !stops && !call.settings().await?.is_enabled(spec.feature) {
        return Err(Failure::refuse(switched_off(call.locale)));
    }
    Ok(())
}

pub fn switched_off(locale: Locale) -> &'static str {
    locale.pick(
        "Máy chủ này đã tắt tính năng đó.",
        "This server has switched that feature off.",
    )
}

/// Why somebody may not, and whom they can ask.
pub fn refusal(decision: &Decision, locale: Locale, owner: u64) -> String {
    match decision {
        Decision::NotWhitelisted(Scope::Bot) => locale
            .pick(
                "Tính năng này chưa mở cho bạn. Chỉ chủ bot <@{}> mở được, bạn nhắn họ nhé.",
                "This is not open to you yet. Only the bot owner <@{}> can change that, so please ask them.",
            )
            .replace("{}", &owner.to_string()),
        Decision::NotWhitelisted(Scope::Server(_)) => locale
            .pick(
                "Máy chủ này chỉ mở tính năng đó cho một số người. Bạn nhờ quản lý máy chủ cho phép nhé.",
                "This server opens that to some people only. Please ask a server manager to allow you.",
            )
            .to_owned(),
        Decision::Denied(rule) => {
            let who = match rule.scope {
                Scope::Bot => locale.pick("chủ bot", "the bot owner"),
                Scope::Server(_) => locale.pick("quản lý máy chủ", "a server manager"),
            };
            format!(
                "{} {}",
                explain(decision, locale),
                locale
                    .pick("Người gỡ được: {}.", "Who can lift it: {}.")
                    .replace("{}", who)
            )
        }
        _ => explain(decision, locale).to_owned(),
    }
}

pub fn explain(decision: &Decision, locale: Locale) -> &'static str {
    match decision {
        Decision::Owner | Decision::Allowed => locale.pick("Được phép.", "Allowed."),
        Decision::NeedsBotOwner => locale.pick(
            "Chỉ chủ bot dùng được lệnh này.",
            "Only the bot owner can use this.",
        ),
        Decision::NeedsServerManager => locale.pick(
            "Bạn cần quyền Quản lý máy chủ.",
            "You need the Manage Server permission.",
        ),
        Decision::Denied(_) => locale.pick(
            "Bạn đang bị chặn dùng tính năng này.",
            "You are blocked from using this.",
        ),
        Decision::NotWhitelisted(Scope::Bot) => locale.pick(
            "Tính năng này chỉ dành cho người được chủ bot cấp quyền.",
            "The bot owner has to give you access to this feature.",
        ),
        Decision::NotWhitelisted(Scope::Server(_)) => locale.pick(
            "Tính năng này chỉ dành cho người được máy chủ cấp quyền.",
            "This server has to give you access to this feature.",
        ),
    }
}

/// Shows exactly what is going to happen, with a button that does it.
pub fn ask(spec: &'static Spec, call: &Call) -> Reply {
    let key = call.app.confirmations.ask(
        call.actor.user,
        call.actor.server,
        call.channel.get(),
        spec.path,
        call.args.clone(),
    );
    let button = |action: &str, label: &str, style| {
        CreateButton::new(format!("confirm:{action}:{key:x}"))
            .label(label)
            .style(style)
    };
    let warning = if spec.effect == Effect::Destroys {
        call.say("\nKhông hoàn tác được.", "\nThis cannot be undone.")
    } else {
        ""
    };
    let text = format!(
        "{}\n**/{}** — {}{}{warning}",
        call.say_to("Bạn xác nhận chứ?", "Do you confirm this?"),
        spec.path,
        call.locale.pick(spec.vi, spec.en),
        described(spec, call),
    );
    // Whoever confirms has to see all of it.
    let long: Vec<String> = call
        .args
        .iter()
        .filter_map(|(name, arg)| match arg {
            Arg::Text(value) if value.chars().count() > SHOWN => Some(format!("{name}:\n{value}")),
            _ => None,
        })
        .collect();
    let mut reply = Reply::text(text).row(CreateActionRow::Buttons(vec![
        button("yes", call.say("Xác nhận", "Confirm"), ButtonStyle::Danger),
        button("no", call.say("Hủy", "Cancel"), ButtonStyle::Secondary),
    ]));
    reply.private = spec.private;
    if !long.is_empty() {
        reply = reply.file("full.txt", long.join("\n\n"));
    }
    reply
}

/// The longest text that a confirmation shows directly.
const SHOWN: usize = 300;

/// Whether everything that a confirmation would show was just said by the person
/// themself, so that there is nothing left to hide.
pub fn was_said(spec: &Spec, args: &Args, message: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        himeko_core::search::fold(text)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let said = words(message);
    args.iter().all(|(name, arg)| match arg {
        Arg::User(id) | Arg::Role(id) | Arg::Channel(id) => said.contains(&id.to_string()),
        Arg::Text(value) => {
            let option = spec.options.iter().find(|option| option.name == name);
            let listed = option.is_some_and(|one| {
                one.choices
                    .iter()
                    .any(|(choice, ..)| *choice == value.as_str())
            });
            listed || words(value).iter().all(|word| said.contains(word))
        }
        Arg::Integer(_) | Arg::Boolean(_) => true,
        Arg::File(_) | Arg::Message(_) => false,
    })
}

/// Says in public only that there is something to confirm. What it is shows up
/// for whoever asked once they click.
pub fn ask_quietly(spec: &'static Spec, call: &Call) -> Reply {
    let key = call.app.confirmations.ask(
        call.actor.user,
        call.actor.server,
        call.channel.get(),
        spec.path,
        call.args.clone(),
    );
    Reply::text(call.say_to(
        "Bạn bấm xem lại rồi xác nhận giúp mình nhé, chỉ bạn thấy thôi.",
        "Please look at this and confirm it. Only you will see it.",
    ))
    .row(CreateActionRow::Buttons(vec![
        CreateButton::new(format!("confirm:show:{key:x}"))
            .label(call.say("Xem và xác nhận", "Look and confirm"))
            .style(ButtonStyle::Primary),
        CreateButton::new(format!("confirm:no:{key:x}"))
            .label(call.say("Hủy", "Cancel"))
            .style(ButtonStyle::Secondary),
    ]))
}

fn described(spec: &Spec, call: &Call) -> String {
    let mut text = String::new();
    let names_one = spec.options.iter().any(|option| option.name == "server_id");
    if names_one
        && !call.args.contains_key("server_id")
        && let Some(server) = call.actor.server
    {
        let name = call
            .context
            .cache
            .guild(server)
            .map(|guild| guild.name.clone());
        let name = name.unwrap_or_default().replace('`', "'");
        let label = call.say("máy chủ này", "this server");
        text.push_str(&format!("\n• {label}: `{name}`"));
    }
    for (name, arg) in &call.args {
        let option = spec.options.iter().find(|option| option.name == name);
        let chosen = |value: &str| {
            let (_, vi, en) = option?.choices.iter().find(|(name, ..)| *name == value)?;
            Some(call.say(vi, en))
        };
        let value = match arg {
            Arg::Text(value) if chosen(value).is_some() => {
                format!("**{}**", chosen(value).unwrap_or_default())
            }
            Arg::Text(value) if name == "server_id" => {
                let server = value.trim().parse().ok().filter(|id| *id != 0);
                let known = server.and_then(|id| {
                    let guild = call.context.cache.guild(serenity::all::GuildId::new(id))?;
                    Some(guild.name.replace('`', "'"))
                });
                format!(
                    "`{}` ({})",
                    crate::call::shorten(&value.replace('`', "'"), 30),
                    known.map_or_else(
                        || call
                            .say("mình không ở trong máy chủ này", "I am not in this server")
                            .to_owned(),
                        |name| format!("`{name}`")
                    )
                )
            }
            Arg::Text(value) => {
                format!(
                    "`{}`",
                    crate::call::shorten(&value.replace('`', "'"), SHOWN)
                )
            }
            Arg::Integer(value) => value.to_string(),
            Arg::Boolean(true) => call.say("có", "yes").to_owned(),
            Arg::Boolean(false) => call.say("không", "no").to_owned(),
            Arg::User(id) => format!("<@{id}>"),
            Arg::Role(id) => format!("<@&{id}>"),
            Arg::Channel(id) => format!("<#{id}>"),
            Arg::Message(message) => message.link(),
            Arg::File(file) => format!("`{}`", file.filename.replace('`', "'")),
        };
        // The example after a colon helps only while typing.
        let label = option.map_or(name.as_str(), |option| call.say(option.vi, option.en));
        let label = label.split([':', '?', ';']).next().unwrap_or(label);
        text.push_str(&format!("\n• {label}: {value}"));
    }
    text
}

/// The table in Discord's form.
pub fn for_discord() -> Vec<CreateCommand> {
    let mut made: Vec<CreateCommand> = Vec::new();
    let mut roots: Vec<&str> = Vec::new();
    for spec in all().filter(|spec| !spec.menu) {
        if roots.contains(&spec.root()) {
            continue;
        }
        roots.push(spec.root());
        let below: Vec<&Spec> = all().filter(|other| other.root() == spec.root()).collect();
        let everywhere = below.iter().any(|spec| spec.place == Place::Anywhere);
        // Discord could hide what only managers may use, but would hide it from
        // the bot owner too. Who may use it is checked with every call.
        let command = if spec.path == spec.root() {
            CreateCommand::new(spec.path)
                .description(spec.en)
                .description_localized("vi", spec.vi)
                .set_options(spec.options.iter().map(option).collect())
        } else {
            let (vi, en) = commands::group(spec.root());
            below.iter().fold(
                CreateCommand::new(spec.root())
                    .description(en)
                    .description_localized("vi", vi),
                |command, sub| {
                    let name = sub.path.split(' ').nth(1).unwrap_or(sub.path);
                    let sub_command =
                        CreateCommandOption::new(CommandOptionType::SubCommand, name, sub.en)
                            .description_localized("vi", sub.vi)
                            .set_sub_options(sub.options.iter().map(option).collect::<Vec<_>>());
                    command.add_option(sub_command)
                },
            )
        };
        let mut contexts = vec![InteractionContext::Guild];
        if everywhere {
            contexts.push(InteractionContext::BotDm);
        }
        made.push(
            command
                .contexts(contexts)
                .integration_types(vec![InstallationContext::Guild]),
        );
    }
    made.extend(all().filter(|spec| spec.menu).map(|spec| {
        CreateCommand::new(spec.en)
            .kind(CommandType::Message)
            .name_localized("vi", spec.vi)
            .contexts(vec![InteractionContext::Guild, InteractionContext::BotDm])
            .integration_types(vec![InstallationContext::Guild])
    }));
    made
}

fn option(option: &Opt) -> CreateCommandOption {
    let kind = match option.kind {
        Kind::Text(_) => CommandOptionType::String,
        Kind::Integer(..) => CommandOptionType::Integer,
        Kind::Boolean => CommandOptionType::Boolean,
        Kind::User => CommandOptionType::User,
        Kind::Role => CommandOptionType::Role,
        Kind::Channel => CommandOptionType::Channel,
        Kind::File | Kind::Message => CommandOptionType::Attachment,
    };
    let mut made = CreateCommandOption::new(kind, option.name, option.en)
        .description_localized("vi", option.vi)
        .required(option.required)
        .set_autocomplete(option.suggest.is_some());
    match option.kind {
        Kind::Text(longest) => made = made.max_length(longest),
        // Discord's builder only takes bounds from zero up. `check` holds all.
        Kind::Integer(low, high) => {
            if let Ok(low) = u64::try_from(low) {
                made = made.min_int_value(low);
            }
            if let Ok(high) = u64::try_from(high) {
                made = made.max_int_value(high);
            }
        }
        _ => {}
    }
    option.choices.iter().fold(made, |made, (value, vi, en)| {
        made.add_string_choice_localized(*en, *value, [("vi", *vi)])
    })
}

/// Whether arguments fit the options. Discord checks what it sends, but the
/// model does not.
pub fn check(spec: &Spec, call: &Call) -> Result<(), String> {
    for (name, arg) in &call.args {
        let Some(option) = spec.options.iter().find(|option| option.name == name) else {
            return Err(format!("unknown argument: {name}"));
        };
        let fits = match (option.kind, arg) {
            (Kind::Text(longest), Arg::Text(value)) => {
                value.chars().count() <= usize::from(longest)
                    && (option.choices.is_empty()
                        || option
                            .choices
                            .iter()
                            .any(|(choice, ..)| *choice == value.as_str()))
            }
            (Kind::Integer(low, high), Arg::Integer(value)) => (low..=high).contains(value),
            (Kind::Boolean, Arg::Boolean(_))
            | (Kind::User, Arg::User(_))
            | (Kind::Role, Arg::Role(_))
            | (Kind::Channel, Arg::Channel(_))
            | (Kind::File, Arg::File(_))
            | (Kind::Message, Arg::Message(_)) => true,
            _ => false,
        };
        if !fits {
            return Err(format!("invalid value for {name}"));
        }
    }
    match spec
        .options
        .iter()
        .find(|option| option.required && !call.args.contains_key(option.name))
    {
        Some(missing) => Err(format!("missing argument: {}", missing.name)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Discord refuses the whole list for one mistake.
    #[test]
    fn the_table_keeps_discords_limits() {
        let mut paths = BTreeSet::new();
        for spec in all() {
            assert!(paths.insert(spec.path), "{} is there twice", spec.path);
            let words: Vec<&str> = spec.path.split(' ').collect();
            assert!(words.len() <= 2, "{}", spec.path);
            for name in words
                .iter()
                .copied()
                .chain(spec.options.iter().map(|option| option.name))
            {
                let fine =
                    |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
                assert!(
                    (1..=32).contains(&name.len()) && name.chars().all(fine),
                    "{name}"
                );
            }
            let texts = spec
                .options
                .iter()
                .flat_map(|option| [option.vi, option.en]);
            for text in texts.chain([spec.vi, spec.en]) {
                assert!(
                    (1..=100).contains(&text.chars().count()),
                    "{}: {text}",
                    spec.path
                );
            }
            assert!(spec.options.len() <= 25);
            let required: Vec<bool> = spec.options.iter().map(|option| option.required).collect();
            assert!(
                required.is_sorted_by(|a, b| a >= b),
                "{}: required options come first",
                spec.path
            );
            for option in spec.options {
                assert!(
                    option.choices.len() <= 25
                        && (option.choices.is_empty() || option.suggest.is_none())
                );
            }
        }
        let roots: BTreeSet<&str> = all().map(Spec::root).collect();
        assert!(roots.len() <= 100);
        for root in roots {
            let below = all().filter(|spec| spec.root() == root).count();
            assert!(below <= 25, "{root}");
            // A command with subcommands cannot be used by itself.
            assert!(find(root).is_none() || below == 1, "{root}");
        }
        assert!(for_discord().len() > 5);
    }

    #[test]
    fn a_command_typed_by_its_name_needs_no_model() {
        for (text, path, user) in [
            ("bantts <@5011> cho mẹ", "bantts", Some(5011)),
            ("Himeko ơi, /unbantts <@!5011> nhé", "unbantts", Some(5011)),
            ("skip đi", "skip", None),
            ("Ping!", "ping", None),
            ("news latest", "news latest", None),
        ] {
            let (spec, args) = typed(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(spec.path, path);
            let given = args.values().find_map(|arg| match arg {
                Arg::User(id) => Some(*id),
                _ => None,
            });
            assert_eq!(given, user, "{text}");
        }
        for text in [
            "",
            "bantts",
            "bantts là gì",
            "bantts thằng Bình",
            "đừng bantts <@5011>",
            "ping của mình cao quá",
            "skip <@5011>",
            "memory list",
            "em ơi",
        ] {
            assert!(typed(text).is_none(), "{text}");
        }
    }

    #[test]
    fn only_what_the_person_said_is_confirmed_in_public() {
        let ban = find("bantts").unwrap();
        let args = Args::from([("user".to_owned(), Arg::User(7))]);
        assert!(was_said(ban, &args, "<@1> bantts <@7> cho mẹ"));
        assert!(!was_said(ban, &args, "tắt tiếng nó đi"));
        let poll = find("poll create").unwrap();
        let args = Args::from([("question".to_owned(), Arg::Text("Tối nay ăn gì?".into()))]);
        assert!(was_said(poll, &args, "tạo poll tối nay ăn gì: lẩu, nướng"));
        assert!(!was_said(poll, &args, "tạo poll đi"));
    }

    #[test]
    fn what_people_ask_to_remember_is_not_shown_to_others() {
        for path in ["memory add", "memory remove", "memory list", "memory clear"] {
            assert!(find(path).unwrap().private, "{path}");
        }
    }

    #[test]
    fn the_owner_can_open_the_bot_without_managing_a_server() {
        for path in ["add", "remove", "mode"] {
            let spec = find(path).unwrap();
            assert!(spec.level == Level::BotOwner && spec.place == Place::Anywhere);
        }
    }

    #[test]
    fn what_destroys_or_belongs_to_the_owner_is_not_offered_to_the_model() {
        for spec in all().filter(|spec| spec.tool) {
            assert!(
                spec.level != Level::BotOwner && spec.effect != Effect::Destroys,
                "{}",
                spec.path
            );
        }
    }
    /// Run with `HIMEKO_WRITE_DOCS=1` to write the list again.
    #[test]
    fn texts_only_name_commands_that_exist() {
        fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|end| end == "rs") {
                    found.push(path);
                }
            }
        }
        let names: BTreeSet<&str> = all().map(|spec| spec.path).collect();
        let groups: BTreeSet<&str> = names
            .iter()
            .filter_map(|name| name.split_once(' '))
            .map(|(group, _)| group)
            .collect();
        let mut files = Vec::new();
        sources(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
            &mut files,
        );
        let mut seen = 0;
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for part in text.split("`/").skip(1) {
                let Some((command, _)) = part.split_once('`') else {
                    continue;
                };
                let mut words = command.split(' ');
                let first = words.next().unwrap_or_default();
                let plain = |word: &str| {
                    !word.is_empty() && word.chars().all(|sign| sign.is_ascii_alphanumeric())
                };
                if !plain(first) {
                    continue;
                }
                seen += 1;
                let second = words.next().filter(|word| plain(word));
                let known = match second {
                    Some(second) => {
                        names.contains(format!("{first} {second}").as_str())
                            || names.contains(first)
                    }
                    None => names.contains(first) || groups.contains(first),
                };
                assert!(known, "{}: `/{command}`", file.display());
            }
        }
        assert!(seen > 50, "{seen}");
    }

    #[test]
    fn the_list_of_commands_is_up_to_date() {
        use std::fmt::Write as _;

        let mut text = String::from(
            "# Commands\n\nThis list is made from the command table by a test. Options in `[ ]` may be left out.\n\n\
             - **Everyone**: whoever may use the feature.\n\
             - **Server**: people with the Manage Server permission.\n\
             - **Owner**: the owner of the bot.\n",
        );
        for (feature, _, name) in commands::FEATURES {
            let _ = write!(
                text,
                "\n## {name}\n\n| Command | What it does | For |\n|---|---|---|\n"
            );
            for spec in all().filter(|spec| spec.feature.name() == *feature) {
                let options: String = spec
                    .options
                    .iter()
                    .filter(|_| !spec.menu)
                    .map(|option| match option.required {
                        true => format!(" {}", option.name),
                        false => format!(" [{}]", option.name),
                    })
                    .collect();
                let what = if spec.menu { "Message menu: " } else { "/" };
                let path = if spec.menu { spec.en } else { spec.path };
                let level = match spec.level {
                    Level::Everyone => "Everyone",
                    Level::ServerManager => "Server",
                    Level::BotOwner => "Owner",
                };
                let _ = writeln!(text, "| `{what}{path}{options}` | {} | {level} |", spec.en);
            }
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/commands.md");
        if std::env::var_os("HIMEKO_WRITE_DOCS").is_some() {
            std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/docs")).unwrap();
            std::fs::write(path, &text).unwrap();
        }
        let written = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        assert!(written == text, "docs/commands.md is out of date");
    }
}
