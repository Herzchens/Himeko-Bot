//! Settings of a server, and the servers the bot is in.

use himeko_core::policy::Feature;
use himeko_core::settings::{Locale, ServerSettings};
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
    let text = settings.export();
    if text.len() > 1800 {
        return Ok(
            Reply::text(call.say("Cài đặt hiện tại:", "Current settings:"))
                .file("settings.json", text),
        );
    }
    Ok(Reply::text(format!("```json\n{text}\n```")))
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
        speech
            .switched_off(&call.app, &call.context, call.server()?)
            .await;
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
        "Cài đặt của máy chủ. Tệp không chứa bí mật nào.",
        "This server's settings. The file holds no secrets.",
    ))
    .file("himeko-settings.json", settings.export()))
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
            "{} {error}",
            call.say("Mình không nhận tệp này:", "I cannot take this file:")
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
    let server = call.server()?;
    let foreign =
        settings.keep_channels(|id| crate::gateway::has_channel(&call.context, server, id));
    call.app
        .change_server(server.get(), move |old| *old = settings)
        .await?;
    let mut text = call
        .say("Đã thay toàn bộ cài đặt.", "All settings were replaced.")
        .to_owned();
    if foreign > 0 {
        text.push_str(&format!(
            " {} **{foreign}**.",
            call.say(
                "Số kênh bị bỏ vì không thuộc máy chủ này:",
                "Channels left out because they are not in this server:"
            )
        ));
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
