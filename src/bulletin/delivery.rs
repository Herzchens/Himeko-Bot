//! Getting news to whoever wants them, once, and correcting them later.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use himeko_core::bulletin::{Category, Item, find_game, game_name};
use himeko_core::greeting::escape;
use himeko_core::policy::{Actor, Feature, Level, Request};
use himeko_core::settings::Locale;
use himeko_store::{ANY, Delivery, Due, Subscription, Times};
use serenity::all::{
    ButtonStyle, ChannelId, Context, CreateActionRow, CreateButton, CreateEmbed, CreateEmbedAuthor,
    CreateEmbedFooter, EditMessage, GuildId, MessageId, Nonce, Permissions, Timestamp, UserId,
};
use serenity::http::HttpError;

use super::sources::SOURCES;
use crate::app::{App, now};
use crate::call::{Failure, Reply, shorten};

const REQUEST: Request<'static> = Request {
    feature: Feature::Bulletin,
    command: "news",
    level: Level::Everyone,
};
const MOST_ATTEMPTS: u32 = 6;

pub const fn category_name(category: Category, locale: Locale) -> &'static str {
    match category {
        Category::Code => locale.pick("Gift code", "Gift code"),
        Category::News => locale.pick("Tin tức", "News"),
        Category::Event => locale.pick("Sự kiện", "Event"),
        Category::Reward => locale.pick("Quà miễn phí", "Free reward"),
        Category::FreeGame => locale.pick("Game miễn phí", "Free game"),
        Category::Update => locale.pick("Cập nhật", "Update"),
    }
}

pub fn render(item: &Item, locale: Locale, now: i64) -> Reply {
    let over = item.ends.is_some_and(|ends| ends <= now);
    let mut text = if item.category == Category::Code {
        format!("## `{}`\n", item.title)
    } else {
        String::new()
    };
    if !item.summary.is_empty() {
        text.push_str(&escape(&item.summary));
        text.push('\n');
    }
    if over {
        text.push_str(locale.pick("**Đã hết hạn**", "**This has ended**"));
    } else if let Some(ends) = item.ends {
        text.push_str(&format!(
            "{} <t:{ends}:f> (<t:{ends}:R>)",
            locale.pick("Kết thúc", "Ends")
        ));
    }
    let game = game_name(&item.game).unwrap_or(&item.game);
    let official = SOURCES
        .iter()
        .any(|source| source.name == item.source && source.official);
    let origin = if official {
        locale.pick("nguồn chính thức", "official source")
    } else {
        locale.pick("nguồn cộng đồng", "community source")
    };
    let mut embed = CreateEmbed::new()
        .author(CreateEmbedAuthor::new(format!(
            "{game} · {}",
            category_name(item.category, locale)
        )))
        .description(shorten(&text, 2000))
        .footer(CreateEmbedFooter::new(format!(
            "{} · {origin}",
            item.source
        )));
    if item.category != Category::Code {
        embed = embed.title(shorten(&item.title, 256));
        if let Some(url) = &item.url {
            embed = embed.url(url);
        }
    }
    if let Some(image) = &item.image {
        embed = embed.image(image);
    }
    if let Some(at) = item
        .published
        .and_then(|at| Timestamp::from_unix_timestamp(at).ok())
    {
        embed = embed.timestamp(at);
    }
    let mut buttons = Vec::new();
    if let Some(url) = item.url.as_ref().filter(|_| !over) {
        let label = if item.category == Category::Code {
            locale.pick("Nhập code", "Redeem")
        } else {
            locale.pick("Xem", "Open")
        };
        buttons.push(CreateButton::new_link(url).label(label));
    }
    buttons.push(
        CreateButton::new(format!("news:sub:{}:{}", item.game, item.category.name()))
            .label(locale.pick("Theo dõi", "Subscribe"))
            .style(ButtonStyle::Secondary),
    );
    buttons.push(
        CreateButton::new("news:dm")
            .label(locale.pick("Chỉ nhắn riêng cho mình", "Only message me privately"))
            .style(ButtonStyle::Secondary),
    );
    Reply::embed(embed).row(CreateActionRow::Buttons(buttons))
}

/// One line for lists.
pub fn row(item: &Item, locale: Locale) -> String {
    let game = game_name(&item.game).unwrap_or(&item.game);
    let title = if item.category == Category::Code {
        format!("`{}` {}", item.title, escape(&shorten(&item.summary, 100)))
    } else {
        let title = escape(&shorten(&item.title, 120));
        // Brackets are escaped, so that a title cannot forge a link.
        item.url
            .as_ref()
            .filter(|url| !url.contains([')', ' ']))
            .map_or_else(|| title.clone(), |url| format!("[{title}]({url})"))
    };
    let ends = item
        .ends
        .map(|ends| format!(" · {} <t:{ends}:R>", locale.pick("hết hạn", "ends")))
        .unwrap_or_default();
    format!(
        "• **{game}** ({}): {title}{ends}",
        category_name(item.category, locale)
    )
}

fn digest(items: &[&Item], locale: Locale) -> Reply {
    let (mut text, mut shown) = (String::new(), 0);
    for item in items {
        let line = row(item, locale);
        if text.chars().count() + line.chars().count() > 3800 {
            break;
        }
        text.push_str(&line);
        text.push('\n');
        shown += 1;
    }
    if shown < items.len() {
        text.push_str(&format!("-# +{} · `/news latest`", items.len() - shown));
    }
    Reply::embed(
        CreateEmbed::new()
            .title(locale.pick("Bản tin game", "Game digest"))
            .description(text),
    )
}

pub async fn watch(app: Arc<App>, context: Context) {
    loop {
        let wait = match send_due(&app, &context).await {
            Ok(wait) => wait,
            Err(error) => {
                tracing::error!(%error, "cannot send news");
                60
            }
        };
        if wait > 0 {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(wait)) => {}
                () = app.bulletin.outgoing.notified() => {}
            }
        }
    }
}

/// Sends what is due. Returns the seconds until there is more to do.
async fn send_due(app: &App, context: &Context) -> Result<u64, himeko_store::Error> {
    let due = app.store.due_messages(now(), 500).await?;
    let any = !due.is_empty();
    let mut jobs: Vec<Vec<Due>> = Vec::new();
    let mut digests = BTreeMap::<(u64, u64), Vec<Due>>::new();
    for one in due {
        if one.urgent || one.sent.is_some() {
            jobs.push(vec![one]);
        } else {
            digests.entry((one.server, one.user)).or_default().push(one);
        }
    }
    jobs.extend(digests.into_values());
    // The order is kept: what is urgent starts first.
    let results: Vec<_> = futures::stream::iter(jobs)
        .map(|job| deliver(app, context, job))
        .buffered(8)
        .collect()
        .await;
    for result in results {
        result?;
    }
    if any {
        return Ok(0);
    }
    let next = app
        .store
        .next_message()
        .await?
        .map_or(3600, |due| due - now());
    Ok(u64::try_from(next.clamp(1, 3600)).unwrap_or(60))
}

async fn deliver(app: &App, context: &Context, job: Vec<Due>) -> Result<(), himeko_store::Error> {
    let at = now();
    let Some(first) = job.first() else {
        return Ok(());
    };
    let ids: Vec<u64> = job.iter().map(|due| due.id).collect();
    let (attempts, target) = (first.attempts, (first.server, first.user));
    match send(app, context, &job, at).await {
        Ok(Some((channel, message))) => {
            let alone = job.len() == 1 && (first.urgent || first.sent.is_some());
            let sent = job
                .iter()
                .map(|due| (due.id, due.item.fingerprint()))
                .collect();
            app.store
                .delivered(sent, channel, alone.then_some(message), now())
                .await
        }
        // It ended before anybody was told, or the server switched news off.
        Ok(None) => app.store.undelivered(ids, None).await,
        Err(error) => {
            let give_up = is_final(&error) || attempts + 1 >= MOST_ATTEMPTS;
            tracing::warn!(server = target.0, give_up, %error, "cannot deliver news");
            let next = (!give_up).then(|| at + (30 << attempts.min(6)));
            app.store.undelivered(ids, next).await
        }
    }
}

/// Trying again cannot help: the place is gone or closed to Himeko.
fn is_final(error: &Failure) -> bool {
    let Failure::Discord(error) = error else {
        return false;
    };
    let serenity::Error::Http(HttpError::UnsuccessfulRequest(answer)) = &**error else {
        return false;
    };
    matches!(
        answer.error.code,
        10_003 | 10_004 | 10_008 | 10_013 | 50_001 | 50_007 | 50_013
    )
}

/// Whether the server still wants news. Whoever gets them privately does not
/// depend on a server.
async fn is_wanted(app: &App, due: &Due) -> Result<bool, himeko_store::Error> {
    Ok(due.user != 0 || app.server(due.server).await?.is_enabled(Feature::Bulletin))
}

async fn send(
    app: &App,
    context: &Context,
    job: &[Due],
    at: i64,
) -> Result<Option<(u64, u64)>, Failure> {
    let first = &job[0];
    if !is_wanted(app, first).await? {
        return Ok(None);
    }
    let locale = if first.user == 0 {
        app.server(first.server).await?.locale
    } else {
        app.user(first.user).await?.locale
    }
    .unwrap_or_default();
    if let Some(message) = first.sent {
        let reply = render(&first.item, locale, at);
        // The text above it, with the mention, stays as it is.
        let edit = EditMessage::new()
            .embeds(reply.embeds)
            .components(reply.rows);
        ChannelId::new(first.channel)
            .edit_message(&context.http, MessageId::new(message), edit)
            .await?;
        return Ok(Some((first.channel, message)));
    }
    let valid: Vec<&Item> = job
        .iter()
        .map(|due| &due.item)
        .filter(|item| item.ends.is_none_or(|ends| ends > at))
        .collect();
    if valid.is_empty() {
        return Ok(None);
    }
    let write = || {
        if first.urgent {
            render(&first.item, locale, at)
        } else {
            digest(&valid, locale)
        }
    };
    // Discord drops a second message with the same nonce, in case the bot
    // stopped, or the answer was lost, between sending and writing it down.
    let nonce = Nonce::String(format!("news{}", first.id));
    let post = |channel: ChannelId, reply: Reply| {
        let message = crate::gateway::message(reply)
            .nonce(nonce.clone())
            .enforce_nonce(true);
        async move { channel.send_message(&context.http, message).await }
    };
    if first.user == 0 {
        let message = post(ChannelId::new(first.channel), write()).await?;
        return Ok(Some((first.channel, message.id.get())));
    }
    let user = UserId::new(first.user);
    if let Some(channel) = public_place(app, context, user, at).await? {
        let mut reply = write();
        let game = game_name(&first.item.game).unwrap_or(&first.item.game);
        reply.content = if first.urgent {
            format!(
                "<@{user}> {} **{game}**",
                locale.pick("ơi, có tin mới từ", "there is news from")
            )
        } else {
            format!(
                "<@{user}> {}",
                locale.pick(
                    "ơi, bản tin hôm nay của bạn đây",
                    "here is your digest for today"
                )
            )
        };
        reply.mentions.push(user);
        match post(channel, reply).await {
            Ok(message) => return Ok(Some((channel.get(), message.id.get()))),
            Err(error) => {
                tracing::info!(%error, "cannot post news in a channel; sending a direct message")
            }
        }
    }
    let direct = user.create_dm_channel(&context.http).await?.id;
    let message = post(direct, write()).await?;
    Ok(Some((direct.get(), message.id.get())))
}

/// The channel somebody is talking in, if news may appear there.
async fn public_place(
    app: &App,
    context: &Context,
    user: UserId,
    at: i64,
) -> Result<Option<ChannelId>, Failure> {
    let Some(place) = app.bulletin.active(user.get(), at) else {
        return Ok(None);
    };
    if app.user(user.get()).await?.news_in_dm
        || !app
            .server(place.server)
            .await?
            .is_enabled(Feature::Bulletin)
    {
        return Ok(None);
    }
    let channel = ChannelId::new(place.channel);
    let server = GuildId::new(place.server);
    let bot = context.cache.current_user().id;
    let (Some((member, own)), Some((_, bots))) = (
        crate::gateway::member_in(context, server, channel, user).await,
        crate::gateway::member_in(context, server, channel, bot).await,
    ) else {
        return Ok(None);
    };
    let needed = Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES | Permissions::EMBED_LINKS;
    let usable = own.view_channel() && bots.contains(needed);
    let actor = Actor {
        user: user.get(),
        server: Some(place.server),
        roles: crate::gateway::roles(server, &member.roles),
        manages_server: false,
    };
    Ok((usable && app.policy.get().check(&actor, &REQUEST).is_allowed()).then_some(channel))
}

/// A click on a button below news. It only ever concerns whoever clicked.
pub async fn press(
    app: &App,
    actor: &Actor,
    locale: Locale,
    custom_id: &str,
) -> Result<Option<Reply>, Failure> {
    let parts: Vec<&str> = custom_id.split(':').collect();
    let decision = app.policy.get().check(actor, &REQUEST);
    if parts[0] == "news" && !decision.is_allowed() {
        return Ok(Some(
            Reply::text(crate::registry::refusal(
                &decision,
                locale,
                app.config.get().bot.owner_id,
            ))
            .private(),
        ));
    }
    if parts[0] == "news"
        && let Some(server) = actor.server
        && !app.server(server).await?.is_enabled(REQUEST.feature)
    {
        let off = crate::registry::switched_off(locale);
        return Ok(Some(Reply::text(off).private()));
    }
    match parts[..] {
        ["news", "dm"] => {
            app.change_user(actor.user, |user| user.news_in_dm = true)
                .await?;
            Ok(Some(Reply::text(locale.pick("Từ giờ mình chỉ nhắn riêng tin game cho bạn. Đổi lại bằng `/news private`.", "From now on I only send you game news privately. Change it with `/news private`.")).private()))
        }
        ["news", "sub", game, category] => {
            let (Some(game), Some(category)) = (find_game(game), Category::from_name(category))
            else {
                return Ok(None);
            };
            let new = Subscription {
                server: 0,
                user: actor.user,
                channel: 0,
                game: game.into(),
                category: category.name().into(),
                delivery: Delivery::Instant,
            };
            app.store.subscribe(new).await?;
            let name = game_name(game).unwrap_or(game);
            Ok(Some(
                Reply::text(format!(
                    "{} **{name}** ({}). {}",
                    locale.pick("Bạn đã theo dõi", "You now follow"),
                    category_name(category, locale),
                    locale.pick(
                        "Xem hoặc bỏ bằng `/news subscriptions`.",
                        "See or change it with `/news subscriptions`."
                    )
                ))
                .private(),
            ))
        }
        _ => Ok(None),
    }
}

/// The middle and the 95th percentile, in seconds.
fn percentiles(mut values: Vec<i64>) -> Option<(i64, i64)> {
    values.sort_unstable();
    let at = |percent: usize| {
        values
            .get((values.len() * percent).div_ceil(100).max(1) - 1)
            .copied()
    };
    Some((at(50)?, at(95)?))
}

/// Published to detected, and detected to sent, measured from real deliveries.
pub fn latency(times: &[Times]) -> String {
    // Midnight exactly means that the source only gave a date.
    let found = times.iter().filter_map(|times| {
        times
            .published
            .filter(|at| at % 86_400 != 0)
            .map(|published| (times.detected - published).max(0))
    });
    let sent = times.iter().map(|times| times.delivered - times.queued);
    let show = |values: Vec<i64>| {
        let count = values.len();
        percentiles(values).map_or_else(
            || "n/a".into(),
            |(middle, high)| format!("P50 {middle} s, P95 {high} s (n={count})"),
        )
    };
    format!(
        "published → detected {} · detected → sent {}",
        show(found.collect()),
        show(sent.collect())
    )
}

/// For subscriptions: an ID or a name, or everything.
pub fn chosen_game(text: Option<&str>) -> Option<&'static str> {
    match text.map(str::trim) {
        None | Some("" | "*" | "all") => Some(ANY),
        Some(text) => find_game(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(category: Category) -> Item {
        Item {
            game: "hsr".into(),
            category,
            identity: "x".into(),
            title: "A](https://evil.example) @everyone".into(),
            summary: "**b**".into(),
            url: Some("https://www.hoyolab.com/article/1".into()),
            image: None,
            source: "hsr-news".into(),
            published: None,
            starts: None,
            ends: Some(100),
        }
    }

    #[tokio::test]
    async fn a_server_that_switched_news_off_gets_none() {
        let config = crate::config::Config::parse("bot: {token: a.b.c, owner_id: 1}\n").unwrap();
        let app = App::new(
            Arc::new(crate::app::Snapshot::new(config)),
            "config.yml".into(),
            himeko_store::Store::in_memory().await.unwrap(),
        )
        .await
        .unwrap();
        let due = |server, user| Due {
            id: 1,
            item: item(Category::News),
            server,
            user,
            channel: 5,
            urgent: true,
            attempts: 0,
            sent: None,
        };
        assert!(is_wanted(&app, &due(7, 0)).await.unwrap());
        app.change_server(7, |settings| {
            settings.disabled.insert(Feature::Bulletin.name().into());
        })
        .await
        .unwrap();
        assert!(!is_wanted(&app, &due(7, 0)).await.unwrap());
        assert!(is_wanted(&app, &due(8, 0)).await.unwrap(), "another server");
        assert!(is_wanted(&app, &due(0, 9)).await.unwrap(), "a person");
    }

    #[test]
    fn a_title_cannot_forge_a_link() {
        let line = row(&item(Category::News), Locale::En);
        assert!(
            line.contains(
                r"A\]\(https\://evil.example\) \@everyone](https://www.hoyolab.com/article/1)"
            ),
            "{line}"
        );
    }

    #[test]
    fn ended_news_lose_their_link_button() {
        let count = |now| match &render(&item(Category::Code), Locale::Vi, now).rows[0] {
            CreateActionRow::Buttons(buttons) => buttons.len(),
            _ => 0,
        };
        assert_eq!((count(99), count(100)), (3, 2));
    }

    #[test]
    fn long_digests_say_what_is_missing() {
        let item = item(Category::Event);
        let reply = digest(&vec![&item; 200], Locale::Vi);
        let text = serde_json::to_value(&reply.embeds[0]).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.chars().count() < 4096 && text.contains("/news latest"));
    }

    #[test]
    fn latency_ignores_inexact_dates() {
        let times = |published, detected| Times {
            published,
            detected,
            queued: detected,
            delivered: detected + 2,
        };
        let text = latency(&[
            times(Some(86_400), 90_000),
            times(Some(86_401), 86_461),
            times(None, 5),
        ]);
        assert_eq!(
            text,
            "published → detected P50 60 s, P95 60 s (n=1) · detected → sent P50 2 s, P95 2 s (n=3)"
        );
        assert!(latency(&[]).contains("n/a"));
    }

    #[test]
    fn everything_is_the_default() {
        assert_eq!(
            (
                chosen_game(None),
                chosen_game(Some("all")),
                chosen_game(Some("Genshin Impact")),
                chosen_game(Some("x"))
            ),
            (Some("*"), Some("*"), Some("genshin"), None)
        );
    }
}
