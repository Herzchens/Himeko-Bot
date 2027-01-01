//! Settings of a server, and the servers the bot is in.

use himeko_core::policy::Feature;
use himeko_core::settings::{Invalid, Locale, ServerSettings, Setting};
use serenity::all::GuildId;

use super::{FEATURES, run};
use crate::call::{Answer, Call, Failure, Reply};
use crate::registry::{Choice, Kind, Opt, Spec};

const LANGUAGES: &[Choice] = &[
    ("vi", "Tiếng Việt", "Vietnamese"),
    ("en", "Tiếng Anh", "English"),
    ("auto", "Theo từng người", "Each member's own"),
];
const SERVER: Opt =
    Opt::new("server_id", Kind::Text(20), "ID máy chủ", "Server ID").suggest(servers);

pub const COMMANDS: &[Spec] = &[
    Spec::new(
        "settings show",
        Feature::Administration,
        "Xem cài đặt của máy chủ",
        "Show this server's settings",
        run!(show),
    )
    .managers()
    .private(),
    Spec::new(
        "settings language",
        Feature::Administration,
        "Ngôn ngữ mặc định của máy chủ",
        "This server's default language",
        run!(language),
    )
    .options(
        &[Opt::new("language", Kind::Text(4), "Ngôn ngữ", "Language")
            .required()
            .choices(LANGUAGES)],
    )
    .managers()
    .changes()
    .private(),
    Spec::new(
        "settings feature",
        Feature::Administration,
        "Bật hoặc tắt một tính năng",
        "Switch a feature on or off",
        run!(feature),
    )
    .options(&[
        Opt::new("feature", Kind::Text(20), "Tính năng", "Feature")
            .required()
            .choices(FEATURES),
        Opt::new("enabled", Kind::Boolean, "Bật?", "On?").required(),
    ])
    .managers()
    .changes()
    .private(),
    Spec::new(
        "settings export",
        Feature::Administration,
        "Tải cài đặt thành tệp, không có bí mật",
        "Get the settings as a file, without secrets",
        run!(export),
    )
    .managers()
    .private()
    .by_hand(),
    Spec::new(
        "settings import",
        Feature::Administration,
        "Thay cài đặt bằng một tệp đã xuất",
        "Replace the settings with an exported file",
        run!(import),
    )
    .options(&[Opt::new("file", Kind::File, "Tệp JSON", "JSON file").required()])
    .managers()
    .destroys()
    .private()
    .by_hand(),
    Spec::new(
        "settings reset",
        Feature::Administration,
        "Đưa cài đặt về mặc định",
        "Restore the default settings",
        run!(reset),
    )
    .managers()
    .destroys()
    .private()
    .by_hand(),
    Spec::new(
        "server list",
        Feature::Administration,
        "Các máy chủ có Himeko",
        "The servers Himeko is in",
        run!(list),
    )
    .owner(),
    Spec::new(
        "server show",
        Feature::Administration,
        "Xem một máy chủ",
        "Look at one server",
        run!(look),
    )
    .options(&[SERVER.required()])
    .owner(),
    Spec::new(
        "server forget",
        Feature::Administration,
        "Xóa mọi dữ liệu của một máy chủ",
        "Delete everything stored about a server",
        run!(forget),
    )
    .options(&[SERVER.required()])
    .owner()
    .destroys(),
    Spec::new(
        "leaveguild",
        Feature::Administration,
        "Rời một máy chủ",
        "Leave a server",
        run!(leave),
    )
    .options(&[SERVER])
    .owner()
    .destroys(),
];

fn servers(app: &crate::app::App, typed: &str) -> Vec<String> {
    let known = app.guilds();
    known
        .into_iter()
        .map(|id| id.to_string())
        .filter(|id| id.starts_with(typed))
        .collect()
}

async fn show(call: &Call) -> Answer {
    let settings = call.settings().await?;
    Ok(Reply::text(crate::call::shorten(
        &in_words(call, &settings),
        1900,
    )))
}

/// What is in force, for people who do not read JSON.
fn in_words(call: &Call, settings: &ServerSettings) -> String {
    let say = |vi: &'static str, en: &'static str| call.say(vi, en);
    let onoff = |on: bool| {
        if on {
            say("bật", "on")
        } else {
            say("tắt", "off")
        }
    };
    let channel = |id: Option<u64>| {
        id.map_or(say("chưa đặt", "not set").to_owned(), |id| {
            format!("<#{id}>")
        })
    };
    let channels = |ids: &std::collections::BTreeSet<u64>| {
        let mut all: Vec<String> = ids.iter().take(10).map(|id| format!("<#{id}>")).collect();
        if ids.len() > 10 {
            all.push(format!("+{}", ids.len() - 10));
        }
        if all.is_empty() {
            say("chưa có", "none").to_owned()
        } else {
            all.join(" ")
        }
    };
    let label = |path: &str, option: &str, value: &str| {
        crate::registry::find(path)
            .and_then(|spec| spec.options.iter().find(|one| one.name == option))
            .and_then(|one| one.choices.iter().find(|(name, ..)| *name == value))
            .map_or_else(
                || value.to_owned(),
                |(_, vi, en)| call.locale.pick(vi, en).to_owned(),
            )
    };
    let name = |value: serde_json::Result<serde_json::Value>| {
        value
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let (speech, talk) = (&settings.speech, &settings.conversation);
    let off: Vec<String> = settings
        .disabled
        .iter()
        .map(|one| format!("`{one}`"))
        .collect();
    [
        format!(
            "**{}** {} · {}",
            say("Ngôn ngữ, múi giờ:", "Language, time zone:"),
            settings
                .locale
                .map_or(say("theo từng người", "each person's own"), |locale| {
                    locale.pick("Tiếng Việt", "English")
                }),
            settings
                .timezone
                .as_deref()
                .unwrap_or(say("mặc định của bot", "the bot's default"))
        ),
        format!(
            "**{}** {}",
            say("Tính năng đã tắt:", "Switched off:"),
            if off.is_empty() {
                say("không có", "nothing").to_owned()
            } else {
                off.join(" ")
            }
        ),
        format!(
            "**{}** {} · {} {} · {} {} · {} {} · 24/7 {} · {} {}",
            say("Đọc tin:", "Reading:"),
            label(
                "speech input",
                "mode",
                &name(serde_json::to_value(speech.input))
            ),
            say("kênh liên kết:", "linked:"),
            channels(&speech.linked_channels),
            say("không đọc:", "never read:"),
            channels(&speech.excluded_channels),
            say("tối đa", "at most"),
            if speech.max_chars == 0 {
                say("không giới hạn", "no limit").to_owned()
            } else {
                format!("{} {}", speech.max_chars, say("ký tự", "characters"))
            },
            if speech.always {
                onoff(true).to_owned()
            } else {
                channels(&speech.stay)
            },
            say("tự vào lại", "returns by itself"),
            onoff(speech.rejoin)
        ),
        format!(
            "**{}** {} · {} {} · {} {}",
            say("Trò chuyện:", "Conversation:"),
            label(
                "conversation mode",
                "mode",
                &name(serde_json::to_value(talk.participation))
            ),
            say("kênh mở:", "open channels:"),
            channels(&talk.channels),
            say("chỉ dẫn riêng", "instructions"),
            if talk.instructions.is_empty() {
                say("chưa có", "none")
            } else {
                say("có", "yes")
            }
        ),
        format!(
            "**{}** {} {} · {} {}",
            say("Chào, tạm biệt:", "Greetings:"),
            say("chào ở", "welcome in"),
            channel(settings.welcome.channel),
            say("tạm biệt ở", "goodbye in"),
            channel(settings.goodbye.channel)
        ),
        format!(
            "**{}** {} · {} {} · {} {}",
            say("Hướng dẫn `/start`:", "Guide of `/start`:"),
            onoff(settings.onboarding.enabled),
            say("nội quy", "rules"),
            channel(settings.onboarding.rules_channel),
            say("số kênh:", "channels:"),
            settings.onboarding.guide.len()
        ),
        format!(
            "**{}** {}",
            say("Góp ý:", "Suggestions:"),
            channel(settings.suggestion_channel)
        ),
        format!(
            "-# {}",
            say(
                "Ai được dùng gì: `/access list`. Bản đầy đủ dạng tệp: `/settings export`.",
                "Who may use what: `/access list`. Everything as a file: `/settings export`."
            )
        ),
    ]
    .join("\n")
}

async fn language(call: &Call) -> Answer {
    let locale = call.text("language").and_then(Locale::from_code);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.locale = locale
        })
        .await?;
    Ok(Reply::text(call.say(
        "Đã đổi ngôn ngữ mặc định. Ai đã tự chọn thì vẫn giữ lựa chọn của họ.",
        "Changed the default language. Personal choices still count first.",
    )))
}

async fn feature(call: &Call) -> Answer {
    let name = call.text("feature").unwrap_or_default().to_owned();
    let enabled = call.boolean("enabled").unwrap_or(true);
    if name == Feature::Administration.name() && !enabled {
        return Err(Failure::refuse(call.say(
            "Không tắt được phần quản trị, vì sẽ không còn cách bật lại.",
            "Administration stays on: there would be no way to switch it back.",
        )));
    }
    let shown = name.clone();
    call.app
        .change_server(call.server()?.get(), move |settings| {
            if enabled {
                settings.disabled.remove(&name);
            } else {
                settings.disabled.insert(name);
            }
        })
        .await?;
    if shown == Feature::Speech.name() && !enabled {
        let speech = &call.app.speech;
        speech.switched_off(&call.app, call.server()?).await;
    }
    Ok(Reply::text(format!(
        "`{shown}`: **{}**",
        if enabled {
            call.say("bật", "on")
        } else {
            call.say("tắt", "off")
        }
    )))
}

async fn export(call: &Call) -> Answer {
    let settings = call.settings().await?;
    Ok(Reply::text(call.say(
        "Cài đặt của máy chủ. Tệp không có bí mật, và không gồm luật truy cập, lệnh cấm, tài liệu hay tiền tố.",
        "This server's settings. The file holds no secrets, and no access rules, bans, documents or prefixes.",
    ))
    .file("himeko-settings.json", settings.export()))
}

fn wrong(call: &Call, error: &Invalid) -> String {
    match (error, call.locale) {
        (error, Locale::En) => error.to_string(),
        (Invalid::Format(why), Locale::Vi) => {
            format!("đây không phải tệp cài đặt hợp lệ (`{why}`)")
        }
        (Invalid::Unknown(name), Locale::Vi) => format!("không có cài đặt `{name}`"),
        (Invalid::Range(name), Locale::Vi) => {
            format!("giá trị của `{name}` quá dài hoặc ngoài khoảng cho phép")
        }
    }
}

fn place(call: &Call, setting: Setting) -> &'static str {
    match setting {
        Setting::Welcome => call.say("lời chào (`/greeting set`)", "welcome (`/greeting set`)"),
        Setting::Goodbye => call.say(
            "lời tạm biệt (`/greeting set`)",
            "goodbye (`/greeting set`)",
        ),
        Setting::Rules => call.say(
            "kênh nội quy (`/onboarding rules`)",
            "rules channel (`/onboarding rules`)",
        ),
        Setting::Suggestions => call.say(
            "kênh góp ý (`/suggestion channel`)",
            "suggestions (`/suggestion channel`)",
        ),
        Setting::Linked => call.say(
            "kênh được đọc (`/speech link`)",
            "channels read aloud (`/speech link`)",
        ),
        Setting::Excluded => call.say(
            "kênh không được đọc (`/speech exclude`)",
            "channels never read aloud (`/speech exclude`)",
        ),
        Setting::Stay => call.say("kênh treo 24/7 (`/247`)", "24/7 channels (`/247`)"),
        Setting::Conversation => call.say(
            "kênh trò chuyện (`/conversation open`)",
            "conversation channels (`/conversation open`)",
        ),
        Setting::Guide => call.say(
            "hướng dẫn người mới (`/onboarding channel`)",
            "guide for newcomers (`/onboarding channel`)",
        ),
    }
}

async fn import(call: &Call) -> Answer {
    let file = call
        .file("file")
        .ok_or_else(|| Failure::Internal("settings import without a file".into()))?;
    if file.size > 64 * 1024 {
        return Err(Failure::refuse(
            call.say("Tệp lớn quá 64 KB.", "The file is larger than 64 KB."),
        ));
    }
    let text = String::from_utf8(file.download().await?).map_err(|_| {
        Failure::refuse(call.say(
            "Tệp không phải văn bản UTF-8.",
            "The file is not UTF-8 text.",
        ))
    })?;
    let mut settings = ServerSettings::import(&text).map_err(|error| {
        Failure::refuse(format!(
            "{} {}",
            call.say("Mình không nhận tệp này:", "I cannot take this file:"),
            wrong(call, &error)
        ))
    })?;
    if settings
        .timezone
        .as_deref()
        .is_some_and(|zone| crate::time::zone(zone).is_none())
    {
        return Err(Failure::refuse(call.say(
            "Múi giờ trong tệp không có thật.",
            "The file names an unknown time zone.",
        )));
    }
    super::ai::keepable(call, &settings.conversation.instructions)?;
    let server = call.server()?;
    let lost = settings.keep_channels(|id| crate::gateway::has_channel(&call.context, server, id));
    let settings = call
        .app
        .change_server(server.get(), move |old| *old = settings)
        .await?;
    if !settings.is_enabled(Feature::Speech) {
        let speech = &call.app.speech;
        speech.switched_off(&call.app, server).await;
    }
    let mut text = call
        .say("Đã thay toàn bộ cài đặt.", "All settings were replaced.")
        .to_owned();
    if !lost.is_empty() {
        text.push(' ');
        text.push_str(call.say(
            "⚠️ Các mục sau mất kênh vì kênh đó không thuộc máy chủ này, bạn đặt lại nhé:",
            "⚠️ These lost a channel that is not in this server; please set them again:",
        ));
        for (setting, id) in lost {
            text.push_str(&format!("\n• {}: `{id}`", place(call, setting)));
        }
        text = crate::call::shorten(&text, 1900);
    }
    Ok(Reply::text(text))
}

async fn reset(call: &Call) -> Answer {
    call.app
        .change_server(call.server()?.get(), |settings| {
            *settings = ServerSettings::default()
        })
        .await?;
    Ok(Reply::text(call.say(
        "Cài đặt đã về mặc định. Luật truy cập vẫn giữ nguyên.",
        "The settings are back to their defaults. Access rules were kept.",
    )))
}

async fn list(call: &Call) -> Answer {
    let mut lines: Vec<String> = Vec::new();
    for id in call.context.cache.guilds() {
        if let Some(guild) = call.context.cache.guild(id) {
            lines.push(format!("{id}  {:>6}  {}", guild.member_count, guild.name));
        }
    }
    lines.sort();
    let title = format!("{}: {}", call.say("Số máy chủ", "Servers"), lines.len());
    Ok(Reply::text(title).file("servers.txt", lines.join("\n")))
}

fn chosen(call: &Call) -> Result<GuildId, Failure> {
    match call.text("server_id") {
        None => call.server(),
        Some(id) => match id.trim().parse() {
            // Discord's and SQLite's numbers end there.
            Ok(id) if (1..=i64::MAX as u64).contains(&id) => Ok(GuildId::new(id)),
            _ => Err(Failure::refuse(
                call.say("ID máy chủ không đúng.", "That is not a server ID."),
            )),
        },
    }
}

async fn look(call: &Call) -> Answer {
    let id = chosen(call)?;
    let known = call
        .context
        .cache
        .guild(id)
        .map(|guild| (guild.name.clone(), guild.member_count, guild.owner_id));
    let Some((name, members, owner)) = known else {
        return Err(Failure::refuse(
            call.say("Mình không ở trong máy chủ đó.", "I am not in that server."),
        ));
    };
    let settings = call.app.server(id.get()).await?;
    let off = settings
        .disabled
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Reply::text(format!(
        "**{}** (`{id}`)\n{}: {members}\n{}: <@{owner}>\n{}: {}",
        name.replace('*', ""),
        call.say("Thành viên", "Members"),
        call.say("Chủ máy chủ", "Owner"),
        call.say("Tính năng đã tắt", "Features off"),
        if off.is_empty() { "—" } else { &off },
    )))
}

async fn forget(call: &Call) -> Answer {
    let id = chosen(call)?;
    let _one_at_a_time = call.app.changing.lock().await;
    let removed = call.app.store.forget_server(id.get()).await?;
    call.app.forget_server(id.get()).await;
    call.app.speech.forget_prefixes(id.get());
    call.app.refresh_policy().await?;
    Ok(Reply::text(format!(
        "{} {removed}",
        call.say("Số bản ghi đã xóa:", "Records deleted:")
    )))
}

async fn leave(call: &Call) -> Answer {
    let id = chosen(call)?;
    if call.context.cache.guild(id).is_none() {
        return Err(Failure::refuse(
            call.say("Mình không ở trong máy chủ đó.", "I am not in that server."),
        ));
    }
    id.leave(&call.context.http).await?;
    Ok(Reply::text(format!(
        "{} `{id}`. {}",
        call.say("Mình đã rời", "I left"),
        call.say(
            "Dữ liệu của máy chủ vẫn còn; xóa bằng `/server forget`.",
            "Its data is still stored; `/server forget` deletes it."
        )
    )))
}
