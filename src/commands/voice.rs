//! Speech: joining, controlling the queue, and how messages are read.

use std::time::Instant;

use himeko_core::flood::Verdict;
use himeko_core::policy::{Effect, Feature, Rule, Scope, Subject, Target};
use himeko_core::settings::{Attribution, Gender, Input, Speed};
use serenity::all::{ChannelId, GetMessages, Permissions, User};

use super::run;
use crate::call::{Answer, Call, Failure, Reply};
use crate::config::Provider;
use crate::registry::{Choice, Kind, Opt, Spec};
use crate::speech::audio;
use crate::speech::rooms::{
    Choice as Account, NotJoined, Request_, Room, Seat, Speech, learn, listeners, lost,
    own_channel, speakable, warning,
};
use crate::speech::session::order_at;

const GENDERS: &[Choice] = &[
    ("female", "Nữ", "Female"),
    ("male", "Nam", "Male"),
    ("default", "Mặc định", "Default"),
];
const INPUTS: &[Choice] = &[
    ("manual", "Chỉ khi được yêu cầu", "Only when asked"),
    (
        "voice_chat",
        "Khung chat của kênh thoại",
        "The voice channel's own chat",
    ),
    ("linked", "Các kênh đã liên kết", "Linked channels"),
    (
        "combined",
        "Kênh đã liên kết và mọi kênh mà người nghe đều xem được",
        "Linked channels and any channel all listeners can read",
    ),
];
const ATTRIBUTIONS: &[Choice] = &[
    ("disabled", "Không đọc tên", "Never say names"),
    ("always", "Luôn đọc tên", "Always say the name"),
    ("on_change", "Khi đổi người nói", "When the speaker changes"),
    (
        "smart",
        "Khi đổi người hoặc sau khi im lặng",
        "On a change or after silence",
    ),
];
pub(super) const USER: Opt = Opt::new("user", Kind::User, "Một người", "One person").required();
const WORD: Opt = Opt::new("word", Kind::Text(100), "Từ viết tắt", "The abbreviation").required();
const PREFIX: Opt = Opt::new(
    "prefix",
    Kind::Text(5),
    "Ví dụ: ! hoặc h.",
    "Such as: ! or h.",
)
.required();
const HERE: Opt = Opt::new(
    "channel",
    Kind::Channel,
    "Bỏ trống là kênh này",
    "Leave empty for this channel",
);
const CHANNEL: Opt = Opt::new("channel", Kind::Channel, "Kênh văn bản", "Text channel").required();

const fn speech(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Speech, vi, en, run)
        .in_server()
        .changes()
        .private()
}

const fn setting(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Administration, vi, en, run)
        .managers()
        .changes()
        .private()
}

pub const COMMANDS: &[Spec] = &[
    speech(
        "join",
        "Vào kênh thoại của bạn và đọc tin nhắn",
        "Join your voice channel and read messages",
        run!(join),
    ),
    speech(
        "leave",
        "Rời kênh thoại",
        "Leave the voice channel",
        run!(leave),
    ),
    speech(
        "shutup",
        "Im ngay: dừng và bỏ mọi tin đang chờ",
        "Silence now: stop and drop everything waiting",
        run!(hush),
    )
    .by_hand(),
    speech("shut", "Như /shutup", "Same as /shutup", run!(hush)).by_hand(),
    speech(
        "skip",
        "Bỏ qua tin đang đọc",
        "Skip the message being read",
        run!(skip),
    ),
    speech("pause", "Tạm dừng đọc", "Pause reading", run!(pause)),
    speech("resume", "Đọc tiếp", "Continue reading", run!(resume)),
    speech(
        "clear",
        "Bỏ các tin đang chờ, đọc nốt tin hiện tại",
        "Drop what is waiting, finish the current message",
        run!(clear),
    ),
    Spec::new(
        "queue",
        Feature::Speech,
        "Xem các tin đang chờ đọc",
        "See the messages waiting to be read",
        run!(queue),
    )
    .in_server()
    .private(),
    speech(
        "say",
        "Đọc một đoạn văn bản trong kênh thoại",
        "Read a text aloud in the voice channel",
        run!(say),
    )
    .options(&[Opt::new("text", Kind::Text(2000), "Văn bản", "Text").required()]),
    Spec::new(
        "gender",
        Feature::Speech,
        "Chọn giọng nam hoặc nữ cho tin của bạn",
        "Choose the voice for your messages",
        run!(gender),
    )
    .options(&[Opt::new("voice", Kind::Text(8), "Giọng", "Voice")
        .required()
        .choices(GENDERS)])
    .changes()
    .private(),
    Spec::new(
        "speed",
        Feature::Speech,
        "Tốc độ đọc tin của bạn, 0.25 đến 2.00",
        "How fast your messages are read, 0.25 to 2.00",
        run!(speed),
    )
    .options(&[Opt::new(
        "speed",
        Kind::Text(6),
        "Ví dụ: 1.25; 1 là bình thường; để trống để xem",
        "Such as 1.25; 1 is normal; empty to look it up",
    )])
    .changes()
    .private(),
    Spec::new(
        "readaloud",
        Feature::Speech,
        "Đọc thành tiếng",
        "Read Aloud",
        run!(read_aloud),
    )
    .options(&[Opt::new("message", Kind::Message, "Tin nhắn", "Message").required()])
    .private()
    .menu(),
    setting(
        "bantts",
        "Không đọc tin của một người nữa (tắt tiếng họ)",
        "Mute somebody for speech: their messages are not read aloud",
        run!(ban),
    )
    .options(&[USER, EVERYWHERE]),
    setting(
        "unbantts",
        "Gỡ cấm giọng nói cho một người",
        "Lift a speech ban",
        run!(unban),
    )
    .options(&[USER, EVERYWHERE]),
    Spec::new(
        "pardon",
        Feature::Administration,
        "Xóa lịch sử phạt spam giọng nói",
        "Clear somebody's speech penalties",
        run!(pardon),
    )
    .options(&[USER])
    .owner()
    .changes(),
    Spec::new(
        "vt add",
        Feature::Administration,
        "Thêm hoặc sửa cách đọc một từ",
        "Add or change how a word is read",
        run!(word_add),
    )
    .options(&[
        WORD,
        Opt::new("meaning", Kind::Text(300), "Đọc là", "Read as").required(),
    ])
    .owner()
    .changes(),
    Spec::new(
        "vt remove",
        Feature::Administration,
        "Xóa một từ khỏi từ điển",
        "Remove a word from the dictionary",
        run!(word_remove),
    )
    .options(&[WORD])
    .owner()
    .changes(),
    Spec::new(
        "vt list",
        Feature::Speech,
        "Xem từ điển viết tắt",
        "See the dictionary",
        run!(word_list),
    )
    .private(),
    setting(
        "prefix add",
        "Bỏ qua lệnh của bot khác có tiền tố này",
        "Skip other bots' commands with this prefix",
        run!(prefix_add),
    )
    .options(&[PREFIX]),
    setting(
        "prefix remove",
        "Đọc lại tin có tiền tố này",
        "Read messages with this prefix again",
        run!(prefix_remove),
    )
    .options(&[PREFIX]),
    Spec::new(
        "prefix list",
        Feature::Speech,
        "Xem các tiền tố bị bỏ qua",
        "See the skipped prefixes",
        run!(prefix_list),
    )
    .in_server()
    .private(),
    setting(
        "prefix scan",
        "Tìm tiền tố từ tin gần đây trong kênh này",
        "Find prefixes in recent messages here",
        run!(prefix_scan),
    ),
    setting(
        "speech input",
        "Chọn kênh nào được đọc",
        "Choose which channels are read",
        run!(input),
    )
    .options(&[Opt::new("mode", Kind::Text(10), "Chế độ", "Mode")
        .required()
        .choices(INPUTS)]),
    setting(
        "speech link",
        "Đọc cả tin trong một kênh văn bản",
        "Also read a text channel",
        run!(link),
    )
    .options(&[CHANNEL]),
    setting(
        "speech unlink",
        "Thôi đọc một kênh văn bản",
        "Stop reading a text channel",
        run!(unlink),
    )
    .options(&[CHANNEL]),
    setting(
        "speech exclude",
        "Không bao giờ đọc một kênh, ví dụ kênh staff",
        "Never read a channel, such as the one for staff",
        run!(exclude),
    )
    .options(&[HERE]),
    setting(
        "speech include",
        "Cho đọc lại kênh đã loại trừ",
        "Allow an excluded channel to be read again",
        run!(include),
    )
    .options(&[HERE]),
    setting(
        "speech names",
        "Khi nào đọc tên người viết",
        "When to say who wrote a message",
        run!(names),
    )
    .options(&[
        Opt::new("mode", Kind::Text(10), "Chế độ", "Mode")
            .required()
            .choices(ATTRIBUTIONS),
        Opt::new(
            "silence",
            Kind::Integer(0, 3600),
            "Số giây im lặng cho chế độ thông minh",
            "Seconds of silence for the smart mode",
        ),
    ]),
    setting(
        "speech limit",
        "Độ dài tối đa của một tin, 0 là không giới hạn",
        "Longest message in characters, 0 for no limit",
        run!(limit),
    )
    .options(&[Opt::new(
        "characters",
        Kind::Integer(0, 4000),
        "Số ký tự",
        "Characters",
    )
    .required()]),
    setting(
        "speech voice",
        "Giọng mặc định của máy chủ",
        "This server's default voice",
        run!(server_voice),
    )
    .options(&[Opt::new("voice", Kind::Text(8), "Giọng", "Voice")
        .required()
        .choices(GENDERS)]),
    setting(
        "speech commands",
        "Đọc “đã dùng một lệnh” thay vì bỏ qua",
        "Announce commands instead of skipping them",
        run!(announce),
    )
    .options(&[Opt::new("announce", Kind::Boolean, "Đọc?", "Announce?").required()]),
    setting(
        "247",
        "Treo Himeko trong kênh thoại cả khi không còn ai",
        "Keep Himeko in the voice channel even when it is empty",
        run!(always),
    )
    .options(&[Opt::new(
        "enabled",
        Kind::Boolean,
        "Bỏ trống để đổi qua lại",
        "Leave empty to switch",
    )]),
    setting(
        "speech rejoin",
        "Tự vào lại khi mất kết nối hoặc khởi động lại",
        "Return after a lost connection or a restart",
        run!(rejoin),
    )
    .options(&[Opt::new("enabled", Kind::Boolean, "Bật?", "On?").required()]),
];

pub(super) const EVERYWHERE: Opt = Opt::new(
    "everywhere",
    Kind::Boolean,
    "Ở mọi máy chủ (chỉ chủ bot)",
    "In every server (bot owner only)",
);

fn connecting(call: &Call) -> &'static str {
    call.say(
        "Mình đang nối vào kênh thoại. Bạn thử lại sau một lát nhé.",
        "I am still connecting to voice. Please try again in a moment.",
    )
}

fn mentions(channels: impl IntoIterator<Item = u64>) -> String {
    let all: Vec<String> = channels.into_iter().map(|id| format!("<#{id}>")).collect();
    all.join(", ")
}

/// The room that is meant, and which account is there.
fn room(call: &Call) -> Result<(Seat, Room), Failure> {
    let server = call.server()?;
    let speech = &call.app.speech;
    let sits = voice_channel(call)?.map(ChannelId::get);
    if let Some(found) = speech.meant(server, sits, call.actor.user) {
        return Ok(found);
    }
    let rooms = speech.rooms_in(server);
    if !rooms.is_empty() {
        return Err(Failure::refuse(format!(
            "{} {}. {}",
            call.say(
                "Mình đang ở nhiều kênh thoại:",
                "I am in several voice channels:"
            ),
            mentions(rooms.iter().map(|room| room.channel)),
            call.say(
                "Bạn vào kênh cần dùng rồi gọi lại lệnh nhé.",
                "Join the one you mean and use the command again.",
            )
        )));
    }
    let shown = speech.members(server).into_iter().any(|(account, _)| {
        speech
            .context(account)
            .is_some_and(|context| own_channel(&context, server).is_some())
    });
    Err(Failure::refuse(if shown {
        connecting(call)
    } else {
        call.say(
            "Mình chưa ở kênh thoại nào. Dùng `/join` nhé.",
            "I am not in a voice channel. Use `/join`.",
        )
    }))
}

/// The people in the caller's voice channel, without bots.
pub(super) fn companions(call: &Call) -> Result<Vec<u64>, Failure> {
    let channel = voice_channel(call)?.ok_or_else(|| {
        Failure::refuse(call.say(
            "Bạn vào kênh thoại trước nhé.",
            "Please join a voice channel first.",
        ))
    })?;
    let guild = call.context.cache.guild(call.server()?);
    let mut people: Vec<u64> = guild
        .map(|guild| {
            listeners(&guild, channel.get())
                .into_iter()
                .map(|user| user.get())
                .collect()
        })
        .unwrap_or_default();
    people.sort_unstable();
    Ok(people)
}

fn voice_channel(call: &Call) -> Result<Option<ChannelId>, Failure> {
    let guild = call.context.cache.guild(call.server()?);
    Ok(guild.and_then(|guild| guild.voice_states.get(&call.user_id())?.channel_id))
}

/// Who may control what others wrote: whoever called Himeko, server managers,
/// the bot owner, and everybody who has to listen.
fn may_control(call: &Call, room: &Room) -> Result<(), Failure> {
    let listens = voice_channel(call)?.is_some_and(|channel| channel.get() == room.channel);
    if listens || call.actor.user == room.owner || call.actor.manages_server || call.is_owner() {
        return Ok(());
    }
    Err(Failure::refuse(call.say(
        "Bạn cần ở trong kênh thoại với mình.",
        "You need to be in the voice channel with me.",
    )))
}

async fn join(call: &Call) -> Answer {
    let server = call.server()?;
    let channel = voice_channel(call)?.ok_or_else(|| {
        Failure::refuse(call.say(
            "Bạn vào kênh thoại trước nhé.",
            "Please join a voice channel first.",
        ))
    })?;
    let speech = &call.app.speech;
    let cache = &call.context.cache;
    let movable = |room: &Room| {
        room.owner == call.actor.user
            || call.is_owner()
            || cache
                .guild(server)
                .is_some_and(|guild| listeners(&guild, room.channel).is_empty())
    };
    // Whoever is not known here is let try: Discord has the last word.
    let able = |user| {
        let Some(guild) = cache.guild(server) else {
            return true;
        };
        let (Some(member), Some(channel)) =
            (guild.members.get(&user), guild.channels.get(&channel))
        else {
            return true;
        };
        let needed = Permissions::VIEW_CHANNEL | Permissions::CONNECT | Permissions::SPEAK;
        guild.user_permissions_in(channel, member).contains(needed)
    };
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    let (mut failed, mut without) = (None, Vec::new());
    loop {
        let (choice, reserved) = speech.reserve(server, channel.get(), &without, movable, able);
        let seat = match (choice, &reserved) {
            (Account::Here(account), _) => {
                let room = speech.room(Seat { server, account });
                if let Some(room) = room.filter(|room| room.lost) {
                    return Err(Failure::refuse(lost(call.locale, room.channel)));
                }
                return Ok(Reply::text(
                    call.say("Mình đang ở đây rồi.", "I am here already."),
                ));
            }
            (_, Some(reserved)) => reserved.seat,
            (Account::Wait, _) if tokio::time::Instant::now() < until => {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                continue;
            }
            (choice, _) => {
                if let Some(error) = failed {
                    return Err(not_joined(call, &error));
                }
                return Err(Failure::refuse(match choice {
                    Account::Busy(channels) => format!(
                        "{} {}.",
                        call.say("Mình đang phục vụ người khác ở", "I am with others in"),
                        mentions(channels)
                    ),
                    _ => connecting(call).to_owned(),
                }));
            }
        };
        let moving = speech.moving(seat).lock_owned();
        let Ok(_moving) = tokio::time::timeout_at(until, moving).await else {
            return Err(Failure::refuse(connecting(call)));
        };
        let mut dropped = 0;
        if let Some(room) = speech.room(seat) {
            // She may have returned to a channel in the meantime.
            if room.channel == channel.get() || !movable(&room) {
                continue;
            }
            dropped = room.session.queue().1.len();
        }
        let joined = speech
            .join(
                &call.app,
                seat,
                channel,
                call.actor.user,
                call.channel.get(),
            )
            .await;
        let channel = match joined {
            Ok(channel) => channel,
            Err(error) => {
                tracing::warn!(%server, account = seat.account, %channel, %error, "cannot join");
                without.push(seat.account);
                if without.len() == 3 {
                    return Err(not_joined(call, &error));
                }
                failed = Some(error);
                continue;
            }
        };
        let mut text = format!("{} <#{channel}>", call.say("Mình đã vào", "I joined"));
        if seat.account > 0
            && let Some(context) = speech.context(seat.account)
        {
            let me = context.cache.current_user().id;
            text.push_str(&format!(" {} <@{me}>", call.say("qua", "as")));
        }
        text.push('.');
        if dropped > 0 {
            text.push_str(&format!(
                " {} {dropped}.",
                call.say(
                    "Số tin đang chờ đã bỏ:",
                    "Waiting messages that were dropped:"
                )
            ));
        }
        return Ok(Reply::text(text));
    }
}

fn not_joined(call: &Call, error: &NotJoined) -> Failure {
    Failure::refuse(if matches!(error, NotJoined::Late) {
        call.say(
            "Máy chủ thoại của Discord không trả lời kịp. Bạn thử lại sau một lát nhé.",
            "Discord's voice server did not answer in time. Please try again in a moment.",
        )
    } else {
        call.say(
            "Mình không vào được kênh đó. Hãy kiểm tra quyền Kết nối và Nói của mình.",
            "I cannot join that channel. Please check my Connect and Speak permissions.",
        )
    })
}

async fn leave(call: &Call) -> Answer {
    let server = call.server()?;
    let speech = &call.app.speech;
    let (seat, _) = room(call)?;
    let _moving = speech.moving(seat).lock_owned().await;
    // Somebody else may have sent her away in the meantime.
    let Some(room) = speech.room(seat) else {
        return Err(room(call)
            .err()
            .unwrap_or_else(|| Failure::refuse(connecting(call))));
    };
    let owner_left = call.context.cache.guild(server).is_some_and(|guild| {
        !listeners(&guild, room.channel)
            .iter()
            .any(|user| user.get() == room.owner)
    });
    let may = call.actor.user == room.owner || call.actor.manages_server || call.is_owner();
    if !may && !(owner_left && may_control(call, &room).is_ok()) {
        return Err(Failure::refuse(call.say(
            "Chỉ người đã gọi mình vào, quản lý máy chủ hoặc chủ bot mới cho mình rời được.",
            "Only whoever called me, a server manager or the bot owner can send me away.",
        )));
    }
    speech.leave(&call.app, seat).await;
    Ok(Reply::text(call.say(
        "Mình đi nhé, hẹn gặp lại.",
        "Goodbye, see you soon.",
    )))
}

async fn hush(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    may_control(call, &room)?;
    let dropped = room.session.hush();
    let mut text = call.say("Mình im rồi.", "I am quiet now.").to_owned();
    if dropped > 0 {
        text.push_str(&format!(
            " {} {dropped}.",
            call.say("Số tin đã bỏ:", "Messages dropped:")
        ));
    }
    Ok(Reply::text(text))
}

async fn skip(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    let own = room
        .session
        .queue()
        .0
        .is_some_and(|(user, _)| user == call.actor.user);
    if !own {
        may_control(call, &room)?;
    }
    let text = match room.session.skip() {
        Some(_) => call.say("Đã bỏ qua.", "Skipped."),
        None => call.say("Mình đang không đọc gì.", "I am not reading anything."),
    };
    Ok(Reply::text(text))
}

async fn pause(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    may_control(call, &room)?;
    let changed = room.session.pause(true);
    Ok(Reply::text(if changed {
        call.say("Đã tạm dừng.", "Paused.")
    } else {
        call.say("Đang tạm dừng sẵn rồi.", "Already paused.")
    }))
}

async fn resume(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    may_control(call, &room)?;
    let changed = room.session.pause(false);
    Ok(Reply::text(if changed {
        call.say("Mình đọc tiếp đây.", "Reading again.")
    } else {
        call.say("Mình có dừng đâu.", "I was not paused.")
    }))
}

async fn clear(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    may_control(call, &room)?;
    Ok(Reply::text(format!(
        "{} {}",
        call.say("Số tin đã bỏ:", "Messages dropped:"),
        room.session.clear()
    )))
}

async fn queue(call: &Call) -> Answer {
    let (_, room) = room(call)?;
    let (current, waiting, paused) = room.session.queue();
    if current.is_none() && waiting.is_empty() {
        return Ok(Reply::text(
            call.say("Hàng đợi trống.", "The queue is empty."),
        ));
    }
    let clean = |text: &str| text.replace(['`', '\n'], " ");
    let mut lines = Vec::new();
    if let Some((user, text)) = current {
        lines.push(format!(
            "{} <@{user}> `{}`",
            if paused { "⏸" } else { "▶" },
            clean(&text)
        ));
    }
    lines.extend(
        waiting
            .iter()
            .take(15)
            .enumerate()
            .map(|(at, (user, text))| format!("{}. <@{user}> `{}`", at + 1, clean(text))),
    );
    if waiting.len() > 15 {
        lines.push(format!("… +{}", waiting.len() - 15));
    }
    Ok(Reply::text(lines.join("\n")))
}

/// Penalties cover everything that is read for somebody.
fn not_silenced(call: &Call) -> Result<(), Failure> {
    match call.app.speech.is_silenced(call.actor.user) {
        Some(until) => Err(Failure::refuse(format!(
            "{} <t:{until}:R>.",
            call.say(
                "Mình đang tạm ngừng đọc cho bạn; hết hạn",
                "I am not reading for you at the moment; this ends"
            )
        ))),
        None => Ok(()),
    }
}

async fn say(call: &Call) -> Answer {
    not_silenced(call)?;
    let text = call.text("text").unwrap_or_default();
    speak(call, &call.user, crate::speech::plain(text)).await
}

/// Reads the words of `author` for whoever asks.
async fn speak(call: &Call, author: &User, text: String) -> Answer {
    let (seat, room) = room(call)?;
    let speech = &call.app.speech;
    if !call.is_owner() {
        match speech.flood(seat.server, call.actor.user, &text, &text) {
            Verdict::Fine => {}
            Verdict::Flooding => {
                speech.penalize(&call.app, call.actor.user).await?;
                not_silenced(call)?;
            }
            verdict => return Err(Failure::refuse(warning(verdict, call.locale))),
        }
    }
    let member = seat.server.member(&call.context, author.id).await;
    // Webhooks and people who left are no members.
    let name = member
        .as_ref()
        .map_or_else(|_| author.display_name(), |member| member.display_name());
    let milliseconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(0));
    let request = Request_ {
        server: seat.server,
        user: call.actor.user,
        author: author.id.get(),
        name,
        order: order_at(milliseconds),
        text,
        written: Instant::now(),
    };
    match call.app.speech.say(&call.app, &[room], request).await? {
        Ok(()) => Ok(Reply::text(call.say("Mình đọc đây.", "Reading it now."))),
        Err(unheard) => Err(Failure::refuse(unheard.text(call.locale))),
    }
}

/// In the voice channel for those who are in it, else as a file.
async fn read_aloud(call: &Call) -> Answer {
    not_silenced(call)?;
    let message = call
        .message("message")
        .ok_or_else(|| Failure::Internal("read aloud without a message".into()))?;
    let text = speakable(&call.context, &message);
    let together = match (call.actor.server, voice_channel(call).ok().flatten()) {
        (Some(server), Some(channel)) => call
            .app
            .speech
            .rooms_in(server.into())
            .iter()
            .any(|room| room.channel == channel.get()),
        _ => false,
    };
    if together {
        return speak(call, &message.author, text).await;
    }
    let settings = call.settings().await?;
    let pieces = match call
        .app
        .speech
        .prepare(&call.app, &settings, call.actor.user, text)
        .await?
    {
        Ok(pieces) => pieces,
        Err(unheard) => return Err(Failure::refuse(unheard.text(call.locale))),
    };
    let mut parts = Vec::new();
    for piece in &pieces {
        match call.app.speech.synthesizer.speak(piece).await {
            Ok(pcm) => parts.push(pcm),
            Err(error) => {
                tracing::warn!(%error, "cannot read a message aloud");
                return Err(Failure::refuse(call.say(
                    "Dịch vụ giọng nói đang không trả lời.",
                    "The speech service does not answer right now.",
                )));
            }
        }
    }
    let file = audio::wav(&parts).map_err(|error| Failure::Internal(error.to_string()))?;
    if file.len() > 9 * 1024 * 1024 {
        return Err(Failure::refuse(call.say(
            "Bản đọc dài quá, Discord không nhận tệp lớn thế.",
            "The recording is too long for a Discord file.",
        )));
    }
    Ok(Reply::text("").file("read-aloud.wav", file))
}

fn chosen_gender(call: &Call) -> Option<Gender> {
    match call.text("voice") {
        Some("male") => Some(Gender::Male),
        Some("female") => Some(Gender::Female),
        _ => None,
    }
}

fn gender_note(call: &Call) -> &'static str {
    if call.app.speech.synthesizer.provider() == Provider::Gtts {
        call.say(
            "\nLưu ý: đang dùng gTTS, vốn chỉ có một giọng nên chưa đổi được ngay.",
            "\nNote: gTTS is in use. It has one voice only, so this has no effect for now.",
        )
    } else {
        ""
    }
}

async fn gender(call: &Call) -> Answer {
    let gender = chosen_gender(call);
    call.app
        .change_user(call.actor.user, move |user| user.gender = gender)
        .await?;
    Ok(Reply::text(format!(
        "{}{}",
        call.say("Đã lưu giọng của bạn.", "Your voice was saved."),
        gender_note(call)
    )))
}

async fn server_voice(call: &Call) -> Answer {
    let gender = chosen_gender(call);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.gender = gender
        })
        .await?;
    Ok(Reply::text(format!(
        "{}{}",
        call.say("Đã lưu giọng mặc định.", "The default voice was saved."),
        gender_note(call)
    )))
}

async fn speed(call: &Call) -> Answer {
    let speed = match call.text("speed") {
        // Only looking must not change anything.
        None => call.app.user(call.actor.user).await?.speed,
        Some(text) => {
            let speed = Speed::parse(text).ok_or_else(|| {
                Failure::refuse(call.say(
                    "Tốc độ phải từ 0.25 đến 2.00, ví dụ `1.25`.",
                    "The speed has to be between 0.25 and 2.00, such as `1.25`.",
                ))
            })?;
            call.app
                .change_user(call.actor.user, move |user| user.speed = speed)
                .await?;
            speed
        }
    };
    Ok(Reply::text(format!(
        "{} **{:.2}×**",
        call.say("Tốc độ đọc của bạn:", "Your reading speed:"),
        speed.factor()
    )))
}

/// Bans or unbans somebody for some features, here or everywhere.
pub(super) async fn set_ban(call: &Call, features: &'static [Feature], banned: bool) -> Answer {
    let everywhere = call.boolean("everywhere").unwrap_or(false);
    if everywhere && !call.is_owner() {
        return Err(Failure::refuse(call.say(
            "Chỉ chủ bot chặn được ở mọi máy chủ.",
            "Only the bot owner can do that everywhere.",
        )));
    }
    let user = call.user_arg("user").unwrap_or_default();
    if banned && call.app.policy.get().is_owner(user) {
        return Err(Failure::refuse(call.say(
            "Không chặn được chủ bot.",
            "The bot owner cannot be banned.",
        )));
    }
    if banned && user == call.context.cache.current_user().id.get() {
        return Err(Failure::refuse(
            call.say("Mình không tự cấm mình được.", "I cannot ban myself."),
        ));
    }
    let owns = call.actor.server.is_some_and(|server| {
        let guild = call.context.cache.guild(server);
        guild.is_some_and(|guild| guild.owner_id.get() == user)
    });
    if banned && owns && !call.is_owner() {
        return Err(Failure::refuse(call.say(
            "Không cấm được chủ máy chủ.",
            "The server owner cannot be banned.",
        )));
    }
    let scope = if everywhere {
        Scope::Bot
    } else {
        Scope::Server(call.server()?.get())
    };
    let mut changed = false;
    {
        let _one_at_a_time = call.app.changing.lock().await;
        for feature in features {
            let rule = Rule {
                scope,
                subject: Subject::User(user),
                target: Target::Feature(*feature),
                effect: Effect::Deny,
            };
            changed |= if banned {
                call.app.store.add_rule(rule).await?
            } else {
                call.app.store.remove_rule(rule).await?
            };
        }
        call.app.refresh_policy().await?;
    }
    if banned && features.contains(&Feature::Speech) {
        call.app
            .speech
            .silence(if everywhere { None } else { call.actor.server }, user);
    }
    let speech = features.contains(&Feature::Speech);
    let place = if everywhere {
        call.say("ở mọi máy chủ", "in every server")
    } else {
        call.say("ở máy chủ này", "in this server")
    };
    let what = if speech {
        call.say(
            "Mình không đọc tin của họ và họ không dùng được giọng nói",
            "I do not read their messages, and they cannot use speech",
        )
    } else {
        call.say("Họ không dùng được AI", "They cannot use the AI")
    };
    let policy = call.app.policy.get();
    let server = call.actor.server;
    let left: Vec<Scope> = policy
        .bans(server, user, features)
        .map(|rule| rule.scope)
        .collect();
    let text = match (banned, changed) {
        (true, true) => format!("{} {what} {place}.", call.say("đã bị cấm.", "is banned now.")),
        (true, false) => call
            .say("đã bị cấm từ trước rồi.", "was banned already.")
            .to_owned(),
        (false, _) if left.contains(&Scope::Bot) => call
            .say(
                "vẫn bị chủ bot cấm ở mọi nơi. Chỉ chủ bot gỡ được, với `everywhere`.",
                "is still banned everywhere by the bot owner, who alone can lift it, with `everywhere`.",
            )
            .to_owned(),
        (false, _) if !left.is_empty() => call
            .say(
                "vẫn còn bị cấm riêng ở máy chủ này. Chạy lại lệnh này mà không có `everywhere`.",
                "is still banned in this server. Run this again without `everywhere`.",
            )
            .to_owned(),
        (false, true) => {
            let closed = features.iter().any(|feature| {
                server.is_some_and(|server| {
                    policy.is_closed_by_owner(server, *feature)
                        || policy.mode(Scope::Server(server), *feature) == himeko_core::policy::Mode::Whitelist
                })
            });
            let mut text = call
                .say("đã được gỡ cấm.", "is no longer banned.")
                .to_owned();
            if closed {
                text.push_str(call.say(
                    " Tính năng này đang chỉ mở cho người được cấp quyền, nên họ vẫn cần được cho phép.",
                    " This is open only to people with access, so they still need to be allowed.",
                ));
            }
            text
        }
        (false, false) => call.say("không bị cấm.", "was not banned.").to_owned(),
    };
    Ok(Reply::text(format!("<@{user}> {text}")))
}

async fn ban(call: &Call) -> Answer {
    set_ban(call, &[Feature::Speech], true).await
}

async fn unban(call: &Call) -> Answer {
    set_ban(call, &[Feature::Speech], false).await
}

async fn pardon(call: &Call) -> Answer {
    let user = call.user_arg("user").unwrap_or_default();
    let removed = call.app.store.pardon(user).await?;
    call.app.speech.pardon(user);
    let text = if removed {
        call.say("đã được xóa lịch sử phạt.", "has a clean record again.")
    } else {
        call.say("không có lịch sử phạt.", "has no penalties.")
    };
    Ok(Reply::text(format!("<@{user}> {text}")))
}

async fn word_add(call: &Call) -> Answer {
    let (word, meaning) = (
        call.text("word").unwrap_or_default().trim().to_owned(),
        call.text("meaning").unwrap_or_default().trim().to_owned(),
    );
    if word.is_empty() || meaning.is_empty() {
        return Err(Failure::refuse(call.say(
            "Từ và cách đọc không được trống.",
            "The word and its reading cannot be empty.",
        )));
    }
    let _one_at_a_time = call.app.changing.lock().await;
    let before = call
        .app
        .store
        .set_word(word.clone(), meaning.clone())
        .await?;
    let count = call.app.refresh_dictionary().await?;
    let before = before
        .map(|old| {
            format!(
                " ({} `{}`)",
                call.say("trước đây:", "before:"),
                old.replace('`', "'")
            )
        })
        .unwrap_or_default();
    Ok(Reply::text(format!(
        "`{}` → `{}`{before}. {} {count}",
        word.replace('`', "'"),
        meaning.replace('`', "'"),
        call.say("Tổng số từ:", "Words in total:")
    )))
}

async fn word_remove(call: &Call) -> Answer {
    let word = call.text("word").unwrap_or_default().to_owned();
    let _one_at_a_time = call.app.changing.lock().await;
    let removed = call.app.store.remove_word(&word).await?;
    call.app.refresh_dictionary().await?;
    Ok(Reply::text(if removed {
        call.say("Đã xóa.", "Removed.")
    } else {
        call.say(
            "Từ điển không có từ đó.",
            "The dictionary does not have that word.",
        )
    }))
}

async fn word_list(call: &Call) -> Answer {
    let words = call.app.store.words().await?;
    let text: String = words
        .iter()
        .map(|(word, meaning)| format!("{word} = {meaning}\n"))
        .collect();
    Ok(
        Reply::text(format!("{} {}", call.say("Số từ:", "Words:"), words.len()))
            .file("dictionary.txt", text),
    )
}

async fn prefix_add(call: &Call) -> Answer {
    let prefix = call
        .text("prefix")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if prefix.is_empty()
        || prefix.contains(char::is_whitespace)
        || prefix.chars().all(char::is_alphabetic)
    {
        return Err(Failure::refuse(call.say(
            "Tiền tố cần có ít nhất một ký hiệu, ví dụ `!`.",
            "A prefix needs at least one sign, such as `!`.",
        )));
    }
    let server = call.server()?.get();
    let new = call
        .app
        .store
        .add_prefix(server, 0, prefix.clone(), false)
        .await?;
    call.app.speech.know_prefix(server, prefix.clone());
    Ok(Reply::text(format!(
        "`{prefix}` {}",
        if new {
            call.say("sẽ được bỏ qua.", "will be skipped.")
        } else {
            call.say("đã có rồi.", "is known already.")
        }
    )))
}

async fn prefix_remove(call: &Call) -> Answer {
    let prefix = call
        .text("prefix")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let server = call.server()?.get();
    let removed = call.app.store.remove_prefix(server, prefix.clone()).await?;
    call.app.speech.forget_prefix(server, &prefix);
    Ok(Reply::text(if removed {
        call.say("Đã gỡ.", "Removed.")
    } else if himeko_core::prefix::COMMON.contains(&prefix.as_str()) {
        call.say(
            "Tiền tố này có sẵn trong mình nên không gỡ được.",
            "That prefix is built in and cannot be removed.",
        )
    } else {
        call.say("Không có tiền tố đó.", "There is no such prefix.")
    }))
}

async fn prefix_list(call: &Call) -> Answer {
    let known = call.app.speech.prefixes(call.server()?.get());
    let list = |prefixes: &[&str]| {
        let quoted: Vec<String> = prefixes.iter().map(|one| format!("`{one}`")).collect();
        quoted.join(" ")
    };
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    let own = if known.is_empty() {
        call.say("chưa có", "none yet").to_owned()
    } else {
        list(&known)
    };
    Ok(Reply::text(format!(
        "{} {own}\n{} {} `owo` `o` `rpg`",
        call.say("Của máy chủ này:", "Of this server:"),
        call.say("Có sẵn:", "Built in:"),
        list(himeko_core::prefix::COMMON),
    )))
}

async fn prefix_scan(call: &Call) -> Answer {
    let server = call.server()?.get();
    let messages = call
        .channel
        .messages(&call.context.http, GetMessages::new().limit(100))
        .await?;
    let mut learner = himeko_core::prefix::Learner::default();
    let mut found = Vec::new();
    let me = call.context.cache.current_user().id;
    // Discord gives the newest first.
    for message in messages.iter().rev().filter(|other| other.author.id != me) {
        if let Some(prefix) = learn(&mut learner, server, message) {
            call.app
                .store
                .add_prefix(server, message.author.id.get(), prefix.clone(), true)
                .await?;
            call.app.speech.know_prefix(server, prefix.clone());
            found.push(format!("`{prefix}`"));
        }
    }
    let text = if found.is_empty() {
        call.say(
            "Không thấy tiền tố nào đủ chắc chắn.",
            "No prefix is certain enough.",
        )
        .to_owned()
    } else {
        found.join(" ")
    };
    Ok(Reply::text(text))
}

async fn input(call: &Call) -> Answer {
    let input = match call.text("mode") {
        Some("manual") => Input::Manual,
        Some("voice_chat") => Input::VoiceChat,
        Some("linked") => Input::Linked,
        _ => Input::Combined,
    };
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.input = input
        })
        .await?;
    let text = match input {
        Input::Manual => call.say(
            "Mình chỉ đọc khi có người dùng `/say`.",
            "I read only what is said with `/say`.",
        ),
        Input::VoiceChat => call.say(
            "Mình đọc phần chat của kênh thoại.",
            "I read the chat of the voice channel.",
        ),
        Input::Linked if settings.speech.linked_channels.is_empty() => call.say(
            "⚠️ Chưa có kênh liên kết nào nên mình sẽ không đọc gì. Thêm kênh bằng `/speech link`.",
            "⚠️ No channel is linked, so I will read nothing. Add one with `/speech link`.",
        ),
        Input::Linked => call.say(
            "Mình chỉ đọc các kênh đã liên kết bằng `/speech link`.",
            "I read only the channels linked with `/speech link`.",
        ),
        Input::Combined => call.say(
            "Mình đọc tin của người đang ở kênh thoại với mình.",
            "I read what the people in my voice channel write.",
        ),
    };
    Ok(Reply::text(text))
}

/// Whether linked channels are read in this mode.
const fn reads_linked(input: Input) -> bool {
    matches!(input, Input::Linked | Input::Combined)
}

async fn link(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or_default();
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            if settings.speech.linked_channels.len() < 50 {
                settings.speech.linked_channels.insert(channel);
                settings.speech.excluded_channels.remove(&channel);
            }
        })
        .await?;
    if !settings.speech.linked_channels.contains(&channel) {
        return Err(Failure::refuse(
            call.say("Tối đa 50 kênh.", "At most 50 channels."),
        ));
    }
    if !reads_linked(settings.speech.input) {
        return Ok(Reply::text(format!(
            "{} <#{channel}>. {}",
            call.say("Đã liên kết", "Linked"),
            call.say(
                "⚠️ Chưa có tác dụng: hãy đặt `/speech input` thành “Các kênh đã liên kết”.",
                "⚠️ No effect yet: set `/speech input` to “Linked channels”."
            )
        )));
    }
    Ok(Reply::text(format!(
        "{} <#{channel}>. {}",
        call.say("Mình sẽ đọc", "I will read"),
        call.say(
            "Người nghe sẽ nghe được cả khi họ không xem được kênh đó.",
            "Listeners will hear it even if they cannot see that channel."
        )
    )))
}

async fn unlink(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or_default();
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.linked_channels.remove(&channel);
        })
        .await?;
    let mut text = format!("{} <#{channel}>.", call.say("Đã bỏ liên kết", "Unlinked"));
    if settings.speech.input == Input::Combined {
        text.push_str(call.say(
            " Mình chỉ còn đọc kênh này khi mọi người nghe đều xem được nó. Muốn chỉ đọc kênh đã liên kết, dùng `/speech input`.",
            " I now read it only while every listener can see it. To read linked channels only, use `/speech input`.",
        ));
    }
    Ok(Reply::text(text))
}

async fn exclude(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or(call.channel.get());
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            if settings.speech.excluded_channels.len() < 50 {
                settings.speech.excluded_channels.insert(channel);
            }
        })
        .await?;
    if !settings.speech.excluded_channels.contains(&channel) {
        return Err(Failure::refuse(
            call.say("Tối đa 50 kênh.", "At most 50 channels."),
        ));
    }
    Ok(Reply::text(format!(
        "{} <#{channel}>. {}",
        call.say("Từ giờ mình không đọc", "From now on I do not read"),
        call.say(
            "Muốn đọc lại thì dùng `/speech include`.",
            "To have it read again, use `/speech include`."
        )
    )))
}

async fn include(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or(call.channel.get());
    let was = call
        .app
        .server(call.server()?.get())
        .await?
        .speech
        .excluded_channels
        .contains(&channel);
    if !was {
        return Ok(Reply::text(format!(
            "<#{channel}> {}",
            call.say("vốn không bị loại trừ.", "was not excluded.")
        )));
    }
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.excluded_channels.remove(&channel);
        })
        .await?;
    Ok(Reply::text(format!(
        "{} <#{channel}>. {}",
        call.say("Đã thôi loại trừ", "No longer excluded:"),
        call.say(
            "Kênh này lại được đọc theo chế độ ở `/speech input`.",
            "It is read again as `/speech input` says."
        )
    )))
}

async fn names(call: &Call) -> Answer {
    let mode = match call.text("mode") {
        Some("disabled") => Attribution::Disabled,
        Some("always") => Attribution::Always,
        Some("on_change") => Attribution::OnChange,
        _ => Attribution::Smart,
    };
    let silence = call
        .integer("silence")
        .and_then(|seconds| u32::try_from(seconds).ok());
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.attribution = mode;
            settings.speech.silence = silence.unwrap_or(settings.speech.silence);
        })
        .await?;
    Ok(Reply::text(match mode {
        Attribution::Disabled => call.say(
            "Mình không đọc tên người nhắn nữa.",
            "I no longer say who wrote something.",
        ),
        Attribution::Always => call.say(
            "Mình đọc tên người nhắn trước mỗi tin.",
            "I say who wrote it before every message.",
        ),
        Attribution::OnChange => call.say(
            "Mình đọc tên khi đổi sang người khác nhắn.",
            "I say the name whenever somebody else writes.",
        ),
        Attribution::Smart => call.say(
            "Mình đọc tên khi đổi người nhắn hoặc sau một lúc im lặng.",
            "I say the name when somebody else writes or after a silence.",
        ),
    }))
}

async fn limit(call: &Call) -> Answer {
    let limit = call
        .integer("characters")
        .and_then(|limit| u32::try_from(limit).ok())
        .unwrap_or_default();
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.max_chars = limit
        })
        .await?;
    Ok(Reply::text(if limit == 0 {
        call.say(
            "Mình đọc tin dài bao nhiêu cũng được.",
            "I read messages of any length.",
        )
        .to_owned()
    } else {
        format!(
            "{} **{limit}**.",
            call.say(
                "Mình bỏ qua tin dài hơn số ký tự này:",
                "I skip messages longer than this many characters:"
            )
        )
    }))
}

async fn announce(call: &Call) -> Answer {
    let on = call.boolean("announce").unwrap_or_default();
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.announce_commands = on
        })
        .await?;
    Ok(Reply::text(if on {
        call.say(
            "Đã bật: khi ai đó dùng lệnh của bot khác, mình đọc “đã dùng một lệnh”.",
            "On: when somebody uses a command of another bot, I say “used a command”.",
        )
    } else {
        call.say(
            "Đã tắt: mình bỏ qua lệnh dành cho bot khác.",
            "Off: I skip commands meant for other bots.",
        )
    }))
}

async fn always(call: &Call) -> Answer {
    let (server, wanted) = (call.server()?, call.boolean("enabled"));
    let speech = &call.app.speech;
    let settings = call.settings().await?;
    let sits = voice_channel(call)?.map(ChannelId::get);
    let rooms = speech.rooms_in(server);
    let occupied: Vec<u64> = rooms.iter().map(|room| room.channel).collect();
    // Where they sit, if something is set there already; else the room meant.
    let here = sits.filter(|channel| settings.speech.stay.contains(channel));
    let channel = match here {
        Some(channel) => Some(channel),
        None if rooms.is_empty() => sits,
        None => Some(room(call)?.1.channel),
    };
    let Some(channel) = channel else {
        if wanted == Some(false) || wanted.is_none() && settings.speech.always {
            call.app
                .change_server(server.get(), |settings| {
                    settings.speech.always = false;
                    settings.speech.stay.clear();
                })
                .await?;
            return Ok(Reply::text(call.say(
                "24/7: **tắt** ở mọi kênh thoại.",
                "24/7: **off** in every voice channel.",
            )));
        }
        return Err(Failure::refuse(call.say(
            "Bạn vào kênh thoại cần treo rồi gọi lại lệnh nhé.",
            "Join the voice channel in which I should stay and use the command again.",
        )));
    };
    let on = wanted.unwrap_or(!settings.speech.stays(channel));
    let present = occupied.contains(&channel);
    call.app
        .change_server(server.get(), move |settings| {
            settings.speech.set_stay(channel, on, &occupied);
        })
        .await?;
    if !on {
        // She may have been alone for long already.
        Speech::look_around(&call.app, server);
        return Ok(Reply::text(format!(
            "24/7 <#{channel}>: {}",
            call.say(
                "**tắt**. Mình sẽ tự rời khi kênh không còn ai trong một phút.",
                "**off**. I leave once the channel has been empty for a minute.",
            )
        )));
    }
    let mut text = format!(
        "24/7 <#{channel}>: {}",
        call.say(
            "**bật**. Mình ở lại cả khi không còn ai, và tự vào lại sau khi khởi động lại.",
            "**on**. I stay even when nobody is left, and return after a restart.",
        )
    );
    if !present {
        text.push(' ');
        text.push_str(call.say(
            "Giờ bạn gọi mình vào kênh bằng `/join` nhé.",
            "Now call me into the channel with `/join`.",
        ));
    }
    Ok(Reply::text(text))
}

async fn rejoin(call: &Call) -> Answer {
    let on = call.boolean("enabled").unwrap_or(true);
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.speech.rejoin = on
        })
        .await?;
    Ok(Reply::text(if on {
        call.say(
            "Đã bật: sau khi khởi động lại, mình tự vào lại kênh thoại nếu còn người.",
            "On: after a restart I return to the voice channel if people are there.",
        )
    } else {
        call.say(
            "Đã tắt: sau khi khởi động lại, bạn cần gọi `/join` (trừ khi `/247` đang bật).",
            "Off: after a restart you have to use `/join`, unless `/247` is on.",
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Listeners may hear a channel that they cannot see, so whoever links it
    /// has to be told in every mode in which that happens.
    #[test]
    fn linking_says_when_a_channel_is_read() {
        let read = [
            Input::Manual,
            Input::VoiceChat,
            Input::Linked,
            Input::Combined,
        ]
        .map(reads_linked);
        assert_eq!(read, [false, false, true, true]);
    }
}
