//! Welcoming people, saying goodbye, and showing newcomers around.

use himeko_core::greeting::{self, Facts};
use himeko_core::policy::Feature;
use himeko_core::settings::{Greeting, ServerSettings};
use serenity::all::{ChannelId, Context, CreateEmbed, GuildId, Member, User};

use super::run;
use crate::app::App;
use crate::call::{Answer, Call, Failure, Reply};
use crate::intelligence::Ask;
use crate::registry::{Choice, Kind, Opt, Spec};

const WHICH: &[Choice] = &[
    ("welcome", "Lời chào", "Welcome"),
    ("goodbye", "Lời tạm biệt", "Goodbye"),
];
const KIND: Opt = Opt::new("which", Kind::Text(8), "Lời nào", "Which one")
    .required()
    .choices(WHICH);
const CHANNEL: Opt = Opt::new("channel", Kind::Channel, "Kênh", "Channel").required();
const ON: Opt = Opt::new("enabled", Kind::Boolean, "Bật?", "On?").required();

const fn setting(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Receptionist, vi, en, run)
        .managers()
        .changes()
        .private()
}

pub const COMMANDS: &[Spec] = &[
    setting(
        "greeting set",
        "Đặt lời chào hoặc tạm biệt",
        "Set the welcome or goodbye text",
        run!(set),
    )
    .options(&[
        KIND,
        CHANNEL,
        Opt::new(
            "text",
            Kind::Text(1500),
            "Dùng được {user} {name} {server} {count}",
            "May contain {user} {name} {server} {count}",
        ),
    ]),
    setting(
        "greeting off",
        "Tắt lời chào hoặc tạm biệt",
        "Switch a greeting off",
        run!(off),
    )
    .options(&[KIND]),
    Spec::new(
        "greeting preview",
        Feature::Receptionist,
        "Xem thử với chính bạn",
        "See it with yourself",
        run!(preview),
    )
    .managers()
    .private()
    .options(&[KIND]),
    setting(
        "onboarding enable",
        "Bật hướng dẫn người mới",
        "Switch the newcomers' guide on",
        run!(enable),
    )
    .options(&[ON]),
    setting(
        "onboarding rules",
        "Chọn kênh nội quy",
        "Choose the channel with the rules",
        run!(rules),
    )
    .options(&[CHANNEL]),
    setting(
        "onboarding channel",
        "Giới thiệu một kênh trong hướng dẫn",
        "Describe a channel in the guide",
        run!(guide),
    )
    .options(&[
        CHANNEL,
        Opt::new(
            "text",
            Kind::Text(150),
            "Để trống để bỏ khỏi hướng dẫn",
            "Leave empty to take it out",
        ),
    ]),
    setting(
        "onboarding smart",
        "Trả lời câu hỏi của người mới từ tài liệu máy chủ",
        "Answer newcomers from the server's documents",
        run!(smart),
    )
    .options(&[ON]),
    Spec::new(
        "start",
        Feature::Receptionist,
        "Hướng dẫn cho người mới",
        "The newcomers' guide",
        run!(start),
    )
    .in_server()
    .private()
    .options(&[Opt::new(
        "question",
        Kind::Text(500),
        "Bạn muốn hỏi gì về máy chủ?",
        "What would you like to know about the server?",
    )]),
];

fn is_welcome(call: &Call) -> bool {
    call.text("which") != Some("goodbye")
}

async fn set(call: &Call) -> Answer {
    let (welcome, channel) = (is_welcome(call), call.channel_arg("channel"));
    let template = call.text("text").unwrap_or_default().trim().to_owned();
    if let Some(name) = greeting::unknown(&template) {
        return Err(Failure::refuse(format!(
            "{} `{{{name}}}`. {} {{user}}, {{name}}, {{server}}, {{count}}.",
            call.say("Không có biến", "There is no placeholder"),
            call.say("Dùng được:", "Available:")
        )));
    }
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            let greeting = Greeting { channel, template };
            if welcome {
                settings.welcome = greeting
            } else {
                settings.goodbye = greeting
            }
        })
        .await?;
    Ok(Reply::text(format!(
        "{}\n\n{}",
        call.say("Đã lưu. Xem thử:", "Saved. It looks like this:"),
        example(call, &settings, welcome)?
    )))
}

fn example(call: &Call, settings: &ServerSettings, welcome: bool) -> Result<String, Failure> {
    Ok(text(
        &call.context,
        settings,
        call.server()?,
        &call.user,
        call.user.display_name(),
        welcome,
    ))
}

async fn off(call: &Call) -> Answer {
    let welcome = is_welcome(call);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            if welcome {
                settings.welcome.channel = None
            } else {
                settings.goodbye.channel = None
            }
        })
        .await?;
    Ok(Reply::text(call.say("Đã tắt.", "Switched off.")))
}

async fn preview(call: &Call) -> Answer {
    Ok(Reply::text(example(
        call,
        &*call.settings().await?,
        is_welcome(call),
    )?))
}

fn text(
    context: &Context,
    settings: &ServerSettings,
    server: GuildId,
    user: &User,
    name: &str,
    welcome: bool,
) -> String {
    let locale = settings.locale.unwrap_or_default();
    let (title, count) = context
        .cache
        .guild(server)
        .map(|guild| (guild.name.clone(), guild.member_count))
        .unwrap_or_default();
    let template = match (
        welcome,
        &settings.welcome.template,
        &settings.goodbye.template,
    ) {
        (true, custom, _) if !custom.is_empty() => custom.as_str(),
        (false, _, custom) if !custom.is_empty() => custom.as_str(),
        (true, ..) => locale.pick(
            "Chào mừng {user} đến với **{server}**! Bạn là thành viên thứ {count}.",
            "Welcome to **{server}**, {user}! You are member number {count}.",
        ),
        (false, ..) => locale.pick(
            "**{name}** đã rời máy chủ. Hẹn gặp lại nhé!",
            "**{name}** has left. See you again!",
        ),
    };
    let mut text = greeting::render(
        template,
        &Facts {
            user: user.id.get(),
            name,
            server: &title,
            count,
        },
    );
    if welcome && settings.onboarding.enabled {
        text.push_str(locale.pick(
            "\n-# Gõ `/start` để xem hướng dẫn.",
            "\n-# Type `/start` for a guide.",
        ));
    }
    text
}

/// Somebody came or went.
pub async fn greet(
    app: &App,
    context: &Context,
    server: GuildId,
    user: &User,
    name: &str,
    welcome: bool,
) -> Result<(), Failure> {
    let settings = app.server(server.get()).await?;
    let greeting = if welcome {
        &settings.welcome
    } else {
        &settings.goodbye
    };
    let Some(channel) = greeting
        .channel
        .filter(|_| settings.is_enabled(Feature::Receptionist) && !user.bot)
        .filter(|channel| crate::gateway::has_channel(context, server, *channel))
    else {
        return Ok(());
    };
    let mut reply = Reply::text(text(context, &settings, server, user, name, welcome));
    if welcome {
        reply.mentions.push(user.id);
    }
    ChannelId::new(channel)
        .send_message(&context.http, crate::gateway::message(reply))
        .await?;
    Ok(())
}

async fn enable(call: &Call) -> Answer {
    let on = call.boolean("enabled").unwrap_or(true);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.onboarding.enabled = on
        })
        .await?;
    Ok(Reply::text(if on {
        call.say(
            "Hướng dẫn người mới: **bật**. Họ xem bằng `/start`.",
            "Guide for newcomers: **on**. They read it with `/start`.",
        )
    } else {
        call.say(
            "Hướng dẫn người mới: **tắt**.",
            "Guide for newcomers: **off**.",
        )
    }))
}

async fn rules(call: &Call) -> Answer {
    let channel = call.channel_arg("channel");
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.onboarding.rules_channel = channel
        })
        .await?;
    Ok(Reply::text(match channel {
        Some(channel) => format!(
            "{} <#{channel}>.",
            call.say("Kênh nội quy:", "Rules channel:")
        ),
        None => call
            .say("Đã bỏ kênh nội quy.", "The rules channel was removed.")
            .to_owned(),
    }))
}

async fn guide(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or_default();
    let text = call.text("text").unwrap_or_default().trim().to_owned();
    let wanted = !text.is_empty();
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            let guide = &mut settings.onboarding.guide;
            if text.is_empty() {
                guide.remove(&channel);
            } else if guide.len() < 25 || guide.contains_key(&channel) {
                guide.insert(channel, text);
            }
        })
        .await?;
    if wanted && !settings.onboarding.guide.contains_key(&channel) {
        return Err(Failure::refuse(call.say(
            "Hướng dẫn đã đủ 25 kênh. Bạn bỏ bớt một kênh trước nhé.",
            "The guide already has 25 channels. Please remove one first.",
        )));
    }
    Ok(Reply::text(format!(
        "{} {}/25",
        call.say(
            "Đã lưu. Số kênh trong hướng dẫn:",
            "Saved. Channels in the guide:"
        ),
        settings.onboarding.guide.len()
    )))
}

async fn smart(call: &Call) -> Answer {
    let on = call.boolean("enabled").unwrap_or(true);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.onboarding.intelligent = on
        })
        .await?;
    Ok(Reply::text(call.say(
        "Đã lưu. Người hỏi vẫn cần có quyền dùng AI.",
        "Saved. Whoever asks still needs access to AI.",
    )))
}

async fn start(call: &Call) -> Answer {
    let (server, settings) = (call.server()?, call.settings().await?);
    let onboarding = &settings.onboarding;
    if !onboarding.enabled {
        return Err(Failure::refuse(call.say(
            "Máy chủ này chưa bật hướng dẫn.",
            "This server has no guide yet.",
        )));
    }
    if let Some(question) = call.text("question") {
        if !onboarding.intelligent {
            return Err(Failure::refuse(call.say(
                "Máy chủ này chưa bật phần hỏi đáp cho người mới.",
                "This server does not answer newcomers' questions.",
            )));
        }
        let spec = crate::registry::find("whisper")
            .ok_or_else(|| Failure::Internal("no command to ask".into()))?;
        crate::registry::allowed(spec, call).await?;
        let ask = Ask {
            question: question.to_owned(),
            task: "A newcomer asks about this server. Answer only from the server's knowledge, and say so if it is not in there.",
            private: true,
            ..Ask::default()
        };
        return Ok(call
            .app
            .intelligence
            .answer(call, ask)
            .await?
            .unwrap_or_default()
            .private());
    }
    let title = call
        .context
        .cache
        .guild(server)
        .map(|guild| guild.name.clone())
        .unwrap_or_default();
    // In large servers the cache does not know everybody.
    let member = server.member(&call.context, call.user_id()).await?;
    let mut lines = Vec::new();
    if let Some(rules) = onboarding
        .rules_channel
        .filter(|channel| can_see(&call.context, &member, *channel))
    {
        lines.push(format!(
            "📜 <#{rules}> — {}",
            call.say("đọc nội quy trước nhé", "please read the rules first")
        ));
    }
    lines.extend(
        onboarding
            .guide
            .iter()
            .filter(|(channel, _)| can_see(&call.context, &member, **channel))
            .map(|(channel, text)| format!("• <#{channel}> — {}", text.replace('\n', " "))),
    );
    if lines.is_empty() {
        lines.push(
            call.say(
                "Quản lý chưa viết hướng dẫn cho các kênh bạn xem được.",
                "There is no description yet of the channels you can see.",
            )
            .to_owned(),
        );
    }
    if onboarding.intelligent {
        lines.push(format!(
            "\n{}",
            call.say(
                "Có thắc mắc? Dùng `/start question:`.",
                "Any questions? Use `/start question:`."
            )
        ));
    }
    Ok(Reply::embed(
        CreateEmbed::new()
            .title(crate::call::shorten(&title, 250))
            .description(crate::call::shorten(&lines.join("\n"), 4000)),
    ))
}

/// Channels that the person cannot see are not even named.
fn can_see(context: &Context, member: &Member, channel: u64) -> bool {
    context.cache.guild(member.guild_id).is_some_and(|guild| {
        // A stored number could be wrong, even 0.
        channel != 0
            && guild
                .channels
                .get(&ChannelId::new(channel))
                .is_some_and(|channel| guild.user_permissions_in(channel, member).view_channel())
    })
}
