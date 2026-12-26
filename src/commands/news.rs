//! Looking up game news and subscribing to them.

use himeko_core::bulletin::{Category, GAMES, find_game, game_name};
use himeko_core::policy::Feature;
use himeko_store::{ANY, Delivery, Known, Subscription};

use super::run;
use crate::app::{App, now};
use crate::bulletin::delivery::{category_name, chosen_game, latency, row};
use crate::bulletin::sources::{GAPS, SOURCES};
use crate::call::{Answer, Call, Failure, Reply, shorten};
use crate::registry::{Choice, Kind, Opt, Spec};

const CATEGORIES: &[Choice] = &[
    ("code", "Gift code", "Gift codes"),
    ("news", "Tin tức", "News"),
    ("event", "Sự kiện", "Events"),
    ("reward", "Quà miễn phí", "Free rewards"),
    ("free_game", "Game miễn phí", "Free games"),
    ("update", "Cập nhật", "Updates"),
];
const DELIVERIES: &[Choice] = &[
    ("instant", "Ngay lập tức", "At once"),
    (
        "digest",
        "Bản tin 9 giờ sáng",
        "A digest at 9 in the morning, Vietnam time",
    ),
    (
        "urgent",
        "Bản tin, riêng code và tin sắp hết hạn gửi ngay",
        "A digest, but codes and what ends soon at once",
    ),
];
const GAME: Opt = Opt::new(
    "game",
    Kind::Text(60),
    "Để trống là mọi game",
    "Every game if empty",
)
.suggest(games);
const CATEGORY: Opt = Opt::new(
    "category",
    Kind::Text(10),
    "Để trống là mọi loại tin",
    "Every kind if empty",
)
.choices(CATEGORIES);
const DELIVERY: Opt = Opt::new(
    "delivery",
    Kind::Text(10),
    "Nhận khi nào, mặc định ngay lập tức",
    "When, at once by default",
)
.choices(DELIVERIES);

const fn news(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Bulletin, vi, en, run)
}

pub const COMMANDS: &[Spec] = &[
    news(
        "news latest",
        "Tin game mới nhất",
        "The latest game news",
        run!(latest),
    )
    .options(&[GAME, CATEGORY]),
    news(
        "news codes",
        "Gift code còn dùng được",
        "Gift codes that still work",
        run!(codes),
    )
    .options(&[GAME]),
    news(
        "news calendar",
        "Những gì sắp kết thúc",
        "What ends soon",
        run!(calendar),
    )
    .options(&[GAME]),
    news(
        "news subscribe",
        "Theo dõi tin game cho riêng bạn",
        "Follow game news for yourself",
        run!(subscribe),
    )
    .options(&[GAME, CATEGORY, DELIVERY])
    .changes()
    .private(),
    news(
        "news unsubscribe",
        "Bỏ theo dõi",
        "Stop following",
        run!(unsubscribe),
    )
    .options(&[GAME, CATEGORY])
    .changes()
    .private(),
    news(
        "news subscriptions",
        "Bạn đang theo dõi những gì",
        "What you follow",
        run!(subscriptions),
    )
    .private(),
    news(
        "news private",
        "Chỉ nhận tin qua tin nhắn riêng",
        "Only get news as direct messages",
        run!(private),
    )
    .options(&[Opt::new("enabled", Kind::Boolean, "Bật?", "On?").required()])
    .changes()
    .private(),
    news(
        "news sources",
        "Nguồn tin, tình trạng và độ trễ",
        "Sources, their health and delays",
        run!(sources),
    )
    .private(),
    news(
        "bulletin add",
        "Gửi tin game vào một kênh",
        "Send game news to a channel",
        run!(add),
    )
    .options(&[
        Opt::new("channel", Kind::Channel, "Kênh nhận tin", "Where to").required(),
        GAME,
        CATEGORY,
        DELIVERY,
    ])
    .managers()
    .changes()
    .private(),
    news(
        "bulletin remove",
        "Ngừng gửi tin của một game",
        "Stop sending the news of a game",
        run!(remove),
    )
    .options(&[GAME, CATEGORY])
    .managers()
    .changes()
    .private(),
    news(
        "bulletin list",
        "Máy chủ đang nhận tin gì",
        "What this server gets",
        run!(list),
    )
    .managers()
    .private(),
];

fn games(_: &App, typed: &str) -> Vec<String> {
    let typed = himeko_core::search::fold(typed);
    GAMES
        .iter()
        .map(|(_, name)| *name)
        .filter(|name| himeko_core::search::fold(name).contains(&typed))
        .take(25)
        .map(str::to_owned)
        .collect()
}

fn unknown_game(call: &Call) -> Failure {
    Failure::refuse(call.say(
        "Mình không theo dõi game đó. Xem danh sách bằng `/news sources`.",
        "I do not follow that game. See the list with `/news sources`.",
    ))
}

/// The game asked about, if any. A gap in coverage is said openly.
fn asked(call: &Call) -> Result<Option<&'static str>, Failure> {
    let Some(text) = call
        .text("game")
        .map(str::trim)
        .filter(|text| !text.is_empty())
    else {
        return Ok(None);
    };
    let game = find_game(text).ok_or_else(|| unknown_game(call))?;
    covered(call, game)?;
    Ok(Some(game))
}

fn covered(call: &Call, game: &str) -> Result<(), Failure> {
    match GAPS.iter().find(|(gap, ..)| *gap == game) {
        Some((_, vi, en)) => Err(Failure::refuse(format!(
            "{} **{}**: {}.",
            call.say("Chưa có nguồn tin cho", "There is no source for"),
            game_name(game).unwrap_or(game),
            call.say(vi, en)
        ))),
        None => Ok(()),
    }
}

fn show(call: &Call, found: &[Known], none: (&str, &str)) -> Reply {
    if found.is_empty() {
        return Reply::text(call.say(none.0, none.1).to_owned());
    }
    let mut text = String::new();
    for known in found {
        let line = row(&known.item, call.locale);
        if text.chars().count() + line.chars().count() > 3900 {
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    Reply::embed(serenity::all::CreateEmbed::new().description(text))
}

async fn latest(call: &Call) -> Answer {
    let category = call.text("category").and_then(Category::from_name);
    let found = call
        .app
        .store
        .news(asked(call)?.map(str::to_owned), category, now(), 15)
        .await?;
    Ok(show(
        call,
        &found,
        ("Chưa có tin nào.", "There is no news yet."),
    ))
}

async fn codes(call: &Call) -> Answer {
    let found = call
        .app
        .store
        .news(
            asked(call)?.map(str::to_owned),
            Some(Category::Code),
            now(),
            40,
        )
        .await?;
    let mut reply = show(
        call,
        &found,
        (
            "Hiện không có code nào mình biết.",
            "I know of no codes right now.",
        ),
    );
    if !found.is_empty() {
        reply.content = call
            .say(
                "-# Code do cộng đồng tổng hợp và có thể hết hạn sớm hơn. Mình không tự nhập code.",
                "-# Collected by the community; a code may end earlier. I never redeem codes.",
            )
            .into();
    }
    Ok(reply)
}

async fn calendar(call: &Call) -> Answer {
    let found = call
        .app
        .store
        .calendar(asked(call)?.map(str::to_owned), now(), 20)
        .await?;
    Ok(show(
        call,
        &found,
        (
            "Các nguồn chưa cho biết thời hạn nào.",
            "The sources gave no end dates.",
        ),
    ))
}

struct Choice_ {
    game: &'static str,
    category: String,
}

fn choice(call: &Call) -> Result<Choice_, Failure> {
    let game = chosen_game(call.text("game")).ok_or_else(|| unknown_game(call))?;
    Ok(Choice_ {
        game,
        category: call.text("category").unwrap_or(ANY).to_owned(),
    })
}

fn describe(call: &Call, subscription: &Subscription) -> String {
    let game = if subscription.game == ANY {
        call.say("Mọi game", "Every game")
    } else {
        game_name(&subscription.game).unwrap_or(&subscription.game)
    };
    let category = Category::from_name(&subscription.category).map_or_else(
        || call.say("mọi loại tin", "everything"),
        |category| category_name(category, call.locale),
    );
    let delivery = DELIVERIES
        .iter()
        .find(|(name, ..)| *name == subscription.delivery.name())
        .map_or("", |(_, vi, en)| call.say(vi, en));
    let channel = if subscription.channel == 0 {
        String::new()
    } else {
        format!(" → <#{}>", subscription.channel)
    };
    format!("**{game}** · {category} · {delivery}{channel}")
}

async fn save(call: &Call, server: u64, user: u64, channel: u64) -> Answer {
    let Choice_ { game, category } = choice(call)?;
    covered(call, game)?;
    let delivery = call
        .text("delivery")
        .and_then(Delivery::from_name)
        .unwrap_or(Delivery::Instant);
    let new = Subscription {
        server,
        user,
        channel,
        game: game.into(),
        category,
        delivery,
    };
    let text = describe(call, &new);
    call.app.store.subscribe(new).await?;
    let mut text = format!("{} {text}", call.say("Đã theo dõi:", "Following:"));
    if !call.app.config.get().bulletin.enabled {
        text.push_str(call.say(
            "\n⚠️ Bản tin game đang tắt trên bot này nên chưa có tin nào được gửi. Chủ bot cần bật nó.",
            "\n⚠️ Game news is switched off for this bot, so nothing is sent yet. The bot owner has to switch it on.",
        ));
    }
    Ok(Reply::text(text))
}

async fn subscribe(call: &Call) -> Answer {
    save(call, 0, call.actor.user, 0).await
}

async fn add(call: &Call) -> Answer {
    save(
        call,
        call.server()?.get(),
        0,
        call.channel_arg("channel").unwrap_or_default(),
    )
    .await
}

async fn drop_(call: &Call, server: u64, user: u64) -> Answer {
    let Choice_ { game, .. } = choice(call)?;
    let category = call.text("category").map(str::to_owned);
    let removed = call
        .app
        .store
        .unsubscribe(server, user, game.into(), category)
        .await?;
    if removed == 0 {
        return Err(Failure::refuse(call.say(
            "Không có mục theo dõi nào khớp. Xem lại danh sách nhé.",
            "Nothing matches. Please look at the list.",
        )));
    }
    Ok(Reply::text(format!(
        "{} {removed}",
        call.say("Đã bỏ theo dõi:", "Removed:")
    )))
}

async fn unsubscribe(call: &Call) -> Answer {
    drop_(call, 0, call.actor.user).await
}

async fn remove(call: &Call) -> Answer {
    drop_(call, call.server()?.get(), 0).await
}

async fn all(call: &Call, server: u64, user: u64) -> Answer {
    let found = call.app.store.subscriptions(server, user).await?;
    if found.is_empty() {
        return Ok(Reply::text(
            call.say("Chưa theo dõi game nào.", "Nothing is followed yet."),
        ));
    }
    let lines: Vec<String> = found
        .iter()
        .map(|subscription| describe(call, subscription))
        .collect();
    Ok(Reply::text(shorten(&lines.join("\n"), 2000)))
}

async fn subscriptions(call: &Call) -> Answer {
    all(call, 0, call.actor.user).await
}

async fn list(call: &Call) -> Answer {
    all(call, call.server()?.get(), 0).await
}

async fn private(call: &Call) -> Answer {
    let on = call.boolean("enabled").unwrap_or(true);
    call.app
        .change_user(call.actor.user, move |user| user.news_in_dm = on)
        .await?;
    Ok(Reply::text(if on {
        call.say(
            "Mình sẽ chỉ nhắn riêng tin game cho bạn.",
            "I will only send you game news privately.",
        )
    } else {
        call.say(
            "Khi bạn đang trò chuyện, mình có thể nhắc bạn ngay trong kênh đó.",
            "While you are chatting, I may tell you in that channel.",
        )
    }))
}

async fn sources(call: &Call) -> Answer {
    let config = call.app.config.get();
    let mut lines = Vec::new();
    for source in SOURCES {
        let off = !config.bulletin.enabled
            || config
                .bulletin
                .without
                .iter()
                .any(|name| name == source.name);
        let state = call.app.bulletin.state(source.name);
        let health = match state {
            _ if off => "⏸️".to_owned(),
            Some(state) if state.failures > 0 => {
                format!("⚠️ {} ×{}", state.error.unwrap_or_default(), state.failures)
            }
            Some(state) => state
                .succeeded
                .map_or_else(|| "…".into(), |at| format!("✅ <t:{at}:R>")),
            None => "…".to_owned(),
        };
        lines.push(format!("`{}` {health}", source.name));
    }
    let games = GAMES
        .iter()
        .filter(|(game, _)| SOURCES.iter().any(|source| source.game == *game))
        .count();
    lines.push(format!(
        "\n**{}** {games}/{}",
        call.say("Game có nguồn tin:", "Games with a source:"),
        GAMES.len()
    ));
    lines.extend(GAPS.iter().map(|(game, vi, en)| {
        format!(
            "❌ {}: {}",
            game_name(game).unwrap_or(game),
            call.say(vi, en)
        )
    }));
    let times = call.app.store.delivery_times(now() - 7 * 86_400).await?;
    lines.push(format!(
        "\n-# {}",
        call.say(
            "✅ lấy tin được · ⚠️ đang lỗi · ⏸️ đang tắt · … chưa kiểm tra",
            "✅ works · ⚠️ failing · ⏸️ switched off · … not checked yet"
        )
    ));
    if !times.is_empty() {
        lines.push(format!("-# {}", latency(&times)));
    }
    Ok(Reply::embed(
        serenity::all::CreateEmbed::new().description(shorten(&lines.join("\n"), 4000)),
    ))
}
