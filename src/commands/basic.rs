//! Commands about the bot itself and the person asking.

use std::time::Instant;

use himeko_core::policy::Feature;
use himeko_core::relation::{Closeness, Manner, Relation};
use himeko_core::settings::{Locale, UserSettings};
use serenity::all::CreateEmbed;

use super::run;
use crate::call::{Answer, Call, Reply};
use crate::registry::{self, Choice, Kind, Opt, Spec};

const LANGUAGES: &[Choice] = &[
    ("vi", "Tiếng Việt", "Vietnamese"),
    ("en", "Tiếng Anh", "English"),
    ("auto", "Tự động", "Automatic"),
];

pub const COMMANDS: &[Spec] = &[
    Spec::new(
        "ping",
        Feature::Utilities,
        "Đo kết nối tới Discord",
        "Measure the connection to Discord",
        run!(ping),
    ),
    Spec::new(
        "info",
        Feature::Utilities,
        "Thông tin về Himeko",
        "About Himeko",
        run!(info),
    ),
    Spec::new(
        "help",
        Feature::Utilities,
        "Các lệnh bạn dùng được",
        "The commands you can use",
        run!(help),
    )
    .private(),
    Spec::new(
        "language",
        Feature::Utilities,
        "Ngôn ngữ Himeko trả lời bạn",
        "The language Himeko answers you in",
        run!(language),
    )
    .options(
        &[Opt::new("language", Kind::Text(4), "Ngôn ngữ", "Language")
            .required()
            .choices(LANGUAGES)],
    )
    .changes()
    .private(),
    Spec::new(
        "privacy view",
        Feature::Utilities,
        "Xem dữ liệu Himeko lưu về bạn",
        "See what Himeko stores about you",
        run!(view),
    )
    .private()
    .by_hand(),
    Spec::new(
        "privacy terms",
        Feature::Utilities,
        "Xem, đồng ý hoặc rút lại điều khoản dùng AI",
        "Read, accept or withdraw from the AI terms",
        run!(terms),
    )
    .private()
    .by_hand(),
    Spec::new(
        "privacy hide",
        Feature::Utilities,
        "Không đưa tin của bạn vào câu hỏi AI của người khác",
        "Keep your messages out of other people's AI questions",
        run!(hide),
    )
    .options(&[Opt::new("hide", Kind::Boolean, "Bật?", "On?").required()])
    .changes()
    .private(),
    Spec::new(
        "privacy delete",
        Feature::Utilities,
        "Xóa dữ liệu Himeko lưu về bạn",
        "Delete what Himeko stores about you",
        run!(delete),
    )
    .destroys()
    .private()
    .by_hand(),
];

async fn ping(call: &Call) -> Answer {
    let started = Instant::now();
    let rest = call
        .context
        .http
        .get_current_user()
        .await
        .map(|_| started.elapsed());
    let heartbeat = call.app.heartbeat(call.context.shard_id).await;
    let missing = call.say("chưa đo được", "not measured yet");
    let time = |time: Option<std::time::Duration>| {
        time.map_or_else(
            || missing.to_owned(),
            |time| format!("{} ms", time.as_millis()),
        )
    };
    Ok(Reply::text(format!(
        "Gateway heartbeat: **{}**\nREST: **{}**",
        // Discord answers the first heartbeat only some time after connecting.
        time(heartbeat),
        time(rest.ok()),
    )))
}

pub const REVISION: Option<&str> = option_env!("HIMEKO_REVISION");

/// Where the source of exactly this version is.
fn source() -> String {
    let repository = env!("CARGO_PKG_REPOSITORY");
    REVISION.map_or_else(
        || repository.to_owned(),
        |revision| format!("{repository}/tree/{revision}"),
    )
}

async fn info(call: &Call) -> Answer {
    let servers = call.context.cache.guild_count();
    let embed = CreateEmbed::new()
        .title("Himeko")
        .url(source())
        .description(call.say(
            "Himeko đọc tin nhắn thành tiếng, trò chuyện và giúp mọi người cùng tham gia.",
            "Himeko reads messages aloud, talks with you and helps everybody take part.",
        ))
        .field(call.say("Phiên bản", "Version"), version(), true)
        .field(
            call.say("Hoạt động từ", "Running since"),
            format!(
                "<t:{}:R>",
                crate::app::now()
                    - i64::try_from(call.app.started.elapsed().as_secs()).unwrap_or(0)
            ),
            true,
        )
        .field(call.say("Máy chủ", "Servers"), servers.to_string(), true)
        .field(
            call.say("Mã nguồn", "Source code"),
            format!(
                "[AGPL-3.0]({}) - {}",
                source(),
                call.say("đúng phiên bản đang chạy", "of the running version")
            ),
            false,
        );
    Ok(Reply::embed(embed))
}

pub fn version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    REVISION.map_or_else(
        || version.to_owned(),
        |revision| format!("{version} ({})", revision.get(..7).unwrap_or(revision)),
    )
}

async fn help(call: &Call) -> Answer {
    let settings = call.settings().await?;
    let policy = call.app.policy.get();
    let mut embed = CreateEmbed::new().title(call.say("Bạn dùng được", "You can use"));
    for feature in Feature::ALL {
        let usable: Vec<&registry::Spec> = registry::all()
            .filter(|spec| spec.feature == *feature && settings.is_enabled(*feature))
            .filter(|spec| spec.place == registry::Place::Anywhere || call.actor.server.is_some())
            .filter(|spec| policy.check(&call.actor, &spec.request()).is_allowed())
            .collect();
        if usable.is_empty() {
            continue;
        }
        let shown = |spec: &registry::Spec| {
            if spec.menu {
                // Discord has these in the menu of a message.
                format!("**{}**", spec.en)
            } else {
                format!("`/{}`", spec.path)
            }
        };
        let explained: Vec<String> = usable
            .iter()
            .map(|spec| format!("{} {}", shown(spec), call.locale.pick(spec.vi, spec.en)))
            .collect();
        let mut text = explained.join("\n");
        // A field holds 1024 characters, and the whole message 6000.
        if text.chars().count() > 700 {
            let names: Vec<String> = usable.iter().map(|spec| shown(spec)).collect();
            text = names.join(" ");
        }
        let title = super::FEATURES
            .iter()
            .find(|(name, ..)| *name == feature.name());
        let title = title.map_or(feature.name(), |(_, vi, en)| call.locale.pick(vi, en));
        embed = embed.field(title, crate::call::shorten(&text, 1024), false);
    }
    // What is missing here exists all the same, and somebody can open it.
    let closed: Vec<&str> = [Feature::Speech, Feature::Intelligence]
        .into_iter()
        .filter(|feature| {
            let request = himeko_core::policy::Request {
                feature: *feature,
                command: "",
                level: himeko_core::policy::Level::Everyone,
            };
            !settings.is_enabled(*feature) || !policy.check(&call.actor, &request).is_allowed()
        })
        .filter_map(|feature| {
            super::FEATURES
                .iter()
                .find(|(name, ..)| *name == feature.name())
                .map(|(_, vi, en)| call.say(vi, en))
        })
        .collect();
    if !closed.is_empty() {
        embed = embed.footer(serenity::all::CreateEmbedFooter::new(format!(
            "{} {}. {}",
            call.say("Chưa mở cho bạn:", "Not open to you:"),
            closed.join(", "),
            call.say(
                "Hỏi quản lý máy chủ hoặc chủ bot để được dùng.",
                "Ask a server manager or the bot owner for access."
            )
        )));
    }
    Ok(Reply::embed(embed))
}

async fn language(call: &Call) -> Answer {
    let chosen = call.text("language").and_then(Locale::from_code);
    call.app
        .change_user(call.actor.user, move |user: &mut UserSettings| {
            user.locale = chosen
        })
        .await?;
    let Some(locale) = chosen else {
        return Ok(Reply::text(call.say(
            "Từ giờ mình theo ngôn ngữ của máy chủ, hoặc ngôn ngữ Discord của bạn.",
            "From now on I follow the server's language, or else your Discord language.",
        )));
    };
    Ok(Reply::text(locale.pick(
        "Từ giờ mình nói tiếng Việt với bạn nhé.",
        "I will speak English with you from now on.",
    )))
}

async fn view(call: &Call) -> Answer {
    let user = call.app.user(call.actor.user).await?;
    let now = crate::app::now();
    let day = now / 86_400;
    let relation: Relation = call.app.store.relation(call.actor.user).await?;
    let relation = relation.settled(now);
    let usage = call.app.store.usage(day, call.actor.user).await?;
    let search = if call.app.config.get().intelligence.search.is_empty() {
        ""
    } else {
        call.say(
            " Khi cần tra web, mình gửi từ khóa (không kèm tên hay ID của bạn) tới dịch vụ tìm kiếm.",
            " When I look something up on the web, the search terms go to a search service, without your name or ID.",
        )
    };
    let days = call.app.config.get().intelligence.keep_conversations_days;
    let kept = if days == 0 {
        call.say(
            "Câu hỏi của bạn và câu trả lời của mình không được lưu lại.",
            "Your questions and my answers are not stored.",
        )
        .to_owned()
    } else {
        match call.locale {
            Locale::Vi => format!(
                "Câu hỏi của bạn và câu trả lời của mình được lưu {days} ngày. `/forget` xóa ngay."
            ),
            Locale::En => format!(
                "Your questions and my answers are kept for {days} days. `/forget` deletes them now."
            ),
        }
    };
    Ok(Reply::text(format!(
        "{}\n{}\n{} {}\n{}\n\n{kept}{search} {}",
        call.say("**Cài đặt của bạn**", "**Your settings**"),
        in_words(call, &user),
        call.say("Lượt hỏi AI hôm nay:", "AI questions today:"),
        usage.requests,
        in_relation(call, &relation, now),
        call.say(
            "Các tin nhắn khác không được lưu, trừ những điều bạn dặn mình ghi nhớ (`/memory list`). Trong bộ nhớ tạm, mình nhớ vài câu bạn vừa nói với mình (`/forget` để quên ngay) và kênh bạn vừa nhắn trong 10 phút để gửi tin game. Độ thân và thái độ của mình với bạn được lưu dưới dạng con số và loại sự việc (như trêu, xin lỗi), không lưu lời bạn nói. Mình còn giữ lượt bầu chọn, đăng ký tin game, quyền sử dụng và lịch sử phạt spam giọng nói nếu có. `/privacy delete` xóa cài đặt, ghi nhớ, độ thân, số lượt dùng, lượt bầu và đăng ký cá nhân; quyền và lịch sử phạt vẫn ở lại.",
            "Other messages are not stored, except what you ask me to remember (`/memory list`). For a short while, in memory only, I remember what you just told me (`/forget` ends that) and, for 10 minutes, the channel you last wrote in, to send you game news there. How close we are and how I feel about you is stored as numbers and kinds of events (such as teasing or an apology), never as your words. I also keep your votes, game news subscriptions, access rules and speech penalties, if there are any. `/privacy delete` removes settings, memories, closeness, usage, votes and personal subscriptions; access rules and penalties stay.",
        ),
    )))
}

/// How close she is to somebody, and whether she is upset with them.
fn in_relation(call: &Call, relation: &Relation, now: i64) -> String {
    let close = match relation.closeness() {
        Closeness::Stranger => call.say("mới quen", "new to me"),
        Closeness::Acquaintance => call.say("người quen", "an acquaintance"),
        Closeness::Familiar => call.say("quen thân", "well known to me"),
        Closeness::Friend => call.say("bạn bè", "a friend"),
        Closeness::CloseFriend => call.say("bạn thân", "a close friend"),
        Closeness::Confidant => call.say("tri kỷ", "a confidant"),
    };
    let manner = match relation.manner(now) {
        Manner::Normal => call.say("bình thường", "normal"),
        Manner::Reserved => call.say("hơi lạnh nhạt", "a little cool"),
        Manner::Dismissive => call.say("đang khó chịu", "upset"),
        Manner::Disengaged => call.say("tạm không muốn trò chuyện", "not talking for a while"),
    };
    format!(
        "{} {close} · {} {manner}",
        call.say("Độ thân:", "Closeness:"),
        call.say("Thái độ hiện tại:", "How I feel now:"),
    )
}

fn in_words(call: &Call, user: &UserSettings) -> String {
    use himeko_core::settings::Gender;
    let accepted = crate::intelligence::terms::Accepted::by(user).is_some();
    let yes = |on: bool| {
        if on {
            call.say("bật", "on")
        } else {
            call.say("tắt", "off")
        }
    };
    format!(
        "{} {} · {} {:.2}× · {} {}\n{} {} · {} {} · {} {} · {} {}",
        call.say("Giọng:", "Voice:"),
        match user.gender {
            None => call.say("mặc định", "default"),
            Some(Gender::Female) => call.say("nữ", "female"),
            Some(Gender::Male) => call.say("nam", "male"),
        },
        call.say("Tốc độ:", "Speed:"),
        user.speed.factor(),
        call.say("Điều khoản AI:", "AI terms:"),
        if accepted {
            call.say("đã đồng ý", "accepted")
        } else {
            call.say("chưa đồng ý", "not accepted")
        },
        call.say("Ngôn ngữ:", "Language:"),
        match user.locale {
            None => call.say("tự động", "automatic"),
            Some(Locale::Vi) => "Tiếng Việt",
            Some(Locale::En) => "English",
        },
        call.say("Múi giờ:", "Time zone:"),
        user.timezone
            .as_deref()
            .unwrap_or_else(|| call.say("theo máy chủ", "the server's")),
        call.say("Ẩn tin khỏi AI:", "Messages hidden from the AI:"),
        yes(user.private),
        call.say("Tin game chỉ nhắn riêng:", "Game news in private only:"),
        yes(user.news_in_dm),
    )
}

async fn terms(call: &Call) -> Answer {
    use crate::intelligence::terms::{Accepted, show};
    let user = call.app.user(call.actor.user).await?;
    Ok(show(call.locale, Accepted::by(&user).is_some()))
}

async fn hide(call: &Call) -> Answer {
    let hide = call.boolean("hide").unwrap_or(true);
    call.app
        .change_user(call.actor.user, move |user| user.private = hide)
        .await?;
    if hide {
        call.app.intelligence.forget_user(call.actor.user);
    }
    Ok(Reply::text(if hide {
        call.say(
            "Từ giờ tin của bạn không đi kèm câu hỏi AI của người khác.",
            "Your messages no longer go along with other people's AI questions.",
        )
    } else {
        call.say(
            "Tin của bạn lại có thể đi kèm câu hỏi AI của người khác, nếu bạn đã đồng ý điều khoản.",
            "Your messages may go along with other people's AI questions again, if you accepted the terms.",
        )
    }))
}

async fn delete(call: &Call) -> Answer {
    let hidden = call.app.user(call.actor.user).await?.private;
    let removed = call
        .app
        .store
        .forget_user(call.actor.user, crate::app::now() / 86_400)
        .await?;
    call.app.forget_user(call.actor.user).await;
    call.app.intelligence.forget_user(call.actor.user);
    crate::intelligence::journal::forget(&call.app, &call.context, call.actor.user);
    crate::intelligence::notice::refresh(&call.app, &call.context, call.actor.user, call.locale)
        .await?;
    let mut text = format!(
        "{} {removed}.",
        call.say(
            "Mình đã xóa dữ liệu của bạn. Riêng số lượt hỏi hôm nay được giữ tới hết ngày. Số mục đã xóa:",
            "Your data has been deleted. Only the number of today's questions stays until the day is over. Entries deleted:"
        )
    );
    if hidden {
        // Deleting must not share more than before.
        call.app
            .change_user(call.actor.user, |user| user.private = true)
            .await?;
        text.push_str(call.say(" `/privacy hide` vẫn bật.", " `/privacy hide` stays on."));
    }
    Ok(Reply::text(text))
}
