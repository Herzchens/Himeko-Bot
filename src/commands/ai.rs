//! Conversation, explanations, summaries and what the server teaches Himeko.

use std::collections::BTreeSet;

use himeko_core::guard::{self, Unfit};
use himeko_core::policy::Feature;
use himeko_core::settings::{Participation, Persona, Role, Style, UserSettings};
use serenity::all::{ChannelId, Message};

use super::run;
use super::voice::{EVERYWHERE, USER, set_ban};
use crate::app::now;
use crate::call::{Answer, Call, Failure, Reply, shorten};
use crate::intelligence::look::pictures;
use crate::intelligence::terms::Accepted;
use crate::intelligence::{Ask, gather, may_read};
use crate::registry::{Choice, Kind, Opt, Spec};

const PERSONAS: &[Choice] = &[
    ("default", "Himeko nguyên bản", "Himeko as she is"),
    ("adult-male", "Nam trưởng thành", "Grown man"),
    ("adult-female", "Nữ trưởng thành", "Grown woman"),
    ("teen-male", "Nam thiếu niên", "Teenage boy"),
    ("teen-female", "Nữ thiếu niên", "Teenage girl"),
    ("older-brother", "Anh trai", "Older brother"),
    ("older-sister", "Chị gái", "Older sister"),
    ("younger-brother", "Em trai", "Younger brother"),
    ("younger-sister", "Em gái", "Younger sister"),
    ("chaotic", "Điên khùng, khó đoán", "Chaotic"),
    ("dominant", "Tổng tài, quyết đoán", "Dominant"),
    ("aristocratic", "Quý tộc, thanh lịch", "Aristocratic"),
    ("cold", "Lạnh lùng, ít lời", "Cold"),
    ("mischievous", "Tinh quái, thích trêu", "Mischievous"),
    ("strict", "Nghiêm khắc, thẳng thắn", "Strict"),
    ("energetic", "Nhiệt huyết, hoạt bát", "Energetic"),
    ("lazy", "Lười biếng, ung dung", "Lazy"),
    ("dramatic", "Kịch tính, khoa trương", "Dramatic"),
];
const ROLES: &[Choice] = &[
    ("girlfriend", "Bạn gái", "Girlfriend"),
    ("boyfriend", "Bạn trai", "Boyfriend"),
    ("off", "Dừng nhập vai", "Stop"),
];
const WORDINGS: &[Choice] = &[
    ("auto", "Tự điều chỉnh", "Automatic"),
    ("casual", "Đời thường", "Casual"),
    ("formal", "Trang trọng", "Formal"),
    ("concise", "Ngắn gọn", "Concise"),
    ("detailed", "Chi tiết", "Detailed"),
    ("academic", "Học thuật", "Academic"),
];
const STYLES: &[Choice] = &[
    ("simple", "Đơn giản", "Simple"),
    ("detailed", "Chi tiết", "Detailed"),
    ("teaching", "Như giảng bài", "Teaching"),
];
const MODES: &[Choice] = &[
    ("explicit", "Chỉ khi được gọi", "Only when addressed"),
    (
        "contextual",
        "Theo mạch trò chuyện",
        "Following the conversation",
    ),
    ("proactive", "Thỉnh thoảng gợi ý", "Occasional suggestions"),
    (
        "natural",
        "Trò chuyện như một thành viên",
        "Chatting like a member",
    ),
];
const QUESTION: Opt = Opt::new("question", Kind::Text(2000), "Câu hỏi", "Question").required();
const PICTURE: Opt = Opt::new(
    "picture",
    Kind::File,
    "Ảnh để Himeko xem hoặc đọc chữ",
    "A picture to look at or read",
);
const MESSAGE: Opt = Opt::new("message", Kind::Message, "Tin nhắn", "Message").required();
const CHANNEL: Opt = Opt::new("channel", Kind::Channel, "Kênh", "Channel").required();
const NAME: Opt = Opt::new(
    "name",
    Kind::Text(60),
    "Tên tài liệu",
    "Name of the document",
)
.required();

const fn menu(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Assistance, vi, en, run)
        .options(&[MESSAGE])
        .private()
        .menu()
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
    Spec::new(
        "ask",
        Feature::Intelligence,
        "Hỏi Himeko",
        "Ask Himeko",
        run!(ask),
    )
    .options(&[
        QUESTION,
        PICTURE,
        Opt::new(
            "private",
            Kind::Boolean,
            "Chỉ mình bạn thấy",
            "Only you see the answer",
        ),
    ])
    .by_hand(),
    Spec::new(
        "whisper",
        Feature::Intelligence,
        "Hỏi riêng Himeko, chỉ bạn thấy",
        "Ask Himeko in private",
        run!(whisper),
    )
    .options(&[QUESTION, PICTURE])
    .private()
    .by_hand(),
    Spec::new(
        "forget",
        Feature::Intelligence,
        "Quên những gì bạn vừa nói với Himeko",
        "Forget what you just told Himeko",
        run!(forget),
    )
    .private()
    .by_hand(),
    Spec::new(
        "memory add",
        Feature::Intelligence,
        "Dặn Himeko luôn nhớ một điều về bạn",
        "Have Himeko always remember something about you",
        run!(remember),
    )
    .options(&[
        Opt::new(
            "content",
            Kind::Text(300),
            "Điều cần nhớ",
            "What to remember",
        )
        .required(),
        Opt::new("reason", Kind::Text(200), "Lý do", "Why"),
    ])
    .changes()
    .private(),
    Spec::new(
        "memory list",
        Feature::Intelligence,
        "Xem những điều Himeko nhớ về bạn",
        "See what Himeko remembers about you",
        run!(memories),
    )
    .private(),
    Spec::new(
        "memory remove",
        Feature::Intelligence,
        "Xóa một điều Himeko nhớ về bạn",
        "Delete something Himeko remembers about you",
        run!(unlearn),
    )
    .options(&[Opt::new(
        "id",
        Kind::Integer(1, i64::MAX >> 11),
        "Số trong /memory list",
        "Number in /memory list",
    )
    .required()])
    .changes()
    .private(),
    Spec::new(
        "memory clear",
        Feature::Intelligence,
        "Xóa mọi điều Himeko nhớ về bạn",
        "Delete everything Himeko remembers about you",
        run!(unlearn_all),
    )
    .destroys()
    .private()
    .by_hand(),
    Spec::new(
        "persona",
        Feature::Intelligence,
        "Chọn phong thái và văn phong Himeko dùng với bạn",
        "Choose how Himeko behaves and words things with you",
        run!(persona),
    )
    .options(&[
        Opt::new("name", Kind::Text(20), "Phong thái", "Persona").choices(PERSONAS),
        Opt::new("style", Kind::Text(10), "Văn phong", "Wording").choices(WORDINGS),
    ])
    .changes()
    .private(),
    Spec::new(
        "roleplay",
        Feature::Intelligence,
        "Nhờ Himeko nhập vai bạn gái hoặc bạn trai tới hết ngày (từ 18 tuổi)",
        "Have Himeko play your girlfriend or boyfriend until the day ends (18+)",
        run!(roleplay),
    )
    .options(&[Opt::new("role", Kind::Text(12), "Vai", "Role")
        .required()
        .choices(ROLES)])
    .changes()
    .by_hand(),
    Spec::new(
        "usage",
        Feature::Intelligence,
        "Lượt AI bạn đã dùng hôm nay",
        "Your AI use today",
        run!(usage),
    )
    .private(),
    Spec::new(
        "explain",
        Feature::Assistance,
        "Giải thích một nội dung hoặc ảnh",
        "Explain a text or picture",
        run!(explain),
    )
    .options(&[
        Opt::new("text", Kind::Text(4000), "Nội dung", "Text"),
        PICTURE,
        Opt::new("style", Kind::Text(10), "Cách giải thích", "Style").choices(STYLES),
    ])
    .by_hand(),
    Spec::new(
        "summarize",
        Feature::Assistance,
        "Tóm tắt kênh, luồng hoặc văn bản",
        "Summarize channels, threads or a text",
        run!(summarize),
    )
    .options(&[
        Opt::new(
            "hours",
            Kind::Integer(1, 168),
            "Bao nhiêu giờ gần đây, mặc định 1",
            "How many recent hours, 1 by default",
        ),
        Opt::new(
            "catchup",
            Kind::Boolean,
            "Từ tin nhắn cuối của bạn trong kênh",
            "Since your last message there",
        ),
        Opt::new(
            "channel",
            Kind::Channel,
            "Kênh hoặc luồng, mặc định là ở đây",
            "Channel or thread, here by default",
        ),
        Opt::new(
            "channel2",
            Kind::Channel,
            "Thêm một kênh",
            "Another channel",
        ),
        Opt::new(
            "channel3",
            Kind::Channel,
            "Thêm một kênh",
            "Another channel",
        ),
        Opt::new("focus", Kind::Text(200), "Chỉ quan tâm tới", "Only about"),
        Opt::new(
            "text",
            Kind::Text(4000),
            "Tóm tắt văn bản này thay vì kênh",
            "Summarize this text instead",
        ),
    ])
    .private()
    .by_hand(),
    menu("askthis", "Hỏi Himeko", "Ask Himeko", run!(ask_this)),
    menu("explainthis", "Giải thích", "Explain", run!(explain_this)),
    menu(
        "summarizethis",
        "Tóm tắt",
        "Summarize",
        run!(summarize_this),
    ),
    menu("teachthis", "Giảng bài", "Teach", run!(teach_this)),
    setting(
        "banai",
        "Cấm một người dùng AI",
        "Ban somebody from AI",
        run!(ban),
    )
    .options(&[USER, EVERYWHERE]),
    setting(
        "unbanai",
        "Gỡ cấm AI cho một người",
        "Lift an AI ban",
        run!(unban),
    )
    .options(&[USER, EVERYWHERE]),
    setting(
        "conversation teasing",
        "Cho phép Himeko cà khịa trong máy chủ",
        "Let Himeko be cheeky in this server",
        run!(teasing),
    )
    .options(&[Opt::new("enabled", Kind::Boolean, "Bật?", "On?").required()]),
    setting(
        "conversation mode",
        "Khi nào Himeko lên tiếng",
        "When Himeko speaks up",
        run!(mode),
    )
    .options(&[Opt::new("mode", Kind::Text(10), "Chế độ", "Mode")
        .required()
        .choices(MODES)]),
    setting(
        "conversation open",
        "Cho Himeko tự lên tiếng trong một kênh",
        "Let Himeko speak up in a channel",
        run!(open),
    )
    .options(&[CHANNEL]),
    setting(
        "conversation close",
        "Himeko chỉ trả lời khi được gọi trong kênh này",
        "Himeko only answers when addressed there",
        run!(close),
    )
    .options(&[CHANNEL]),
    setting(
        "conversation instructions",
        "Giọng điệu và chủ đề riêng của máy chủ",
        "This server's own tone and topics",
        run!(instructions),
    )
    .options(&[Opt::new(
        "text",
        Kind::Text(2000),
        "Để trống để xóa",
        "Leave empty to remove",
    )]),
    setting(
        "knowledge add",
        "Dạy Himeko một tài liệu của máy chủ",
        "Teach Himeko a document of this server",
        run!(knowledge_add),
    )
    .options(&[
        NAME,
        Opt::new("text", Kind::Text(4000), "Nội dung", "Text"),
        Opt::new(
            "file",
            Kind::File,
            "Hoặc tệp .txt, .md",
            "Or a .txt or .md file",
        ),
    ]),
    setting(
        "knowledge link",
        "Dùng một trang web công khai làm tài liệu",
        "Use a public web page as a document",
        run!(knowledge_link),
    )
    .options(&[
        NAME,
        Opt::new(
            "url",
            Kind::Text(500),
            "Địa chỉ https://",
            "https:// address",
        )
        .required(),
    ]),
    setting(
        "knowledge refresh",
        "Tải lại các trang đã liên kết",
        "Load the linked pages again",
        run!(knowledge_refresh),
    ),
    setting(
        "knowledge remove",
        "Xóa một tài liệu",
        "Remove a document",
        run!(knowledge_remove),
    )
    .options(&[NAME]),
    Spec::new(
        "knowledge list",
        Feature::Administration,
        "Xem các tài liệu",
        "See the documents",
        run!(knowledge_list),
    )
    .managers()
    .private(),
];

const AI: &[Feature] = &[Feature::Intelligence, Feature::Assistance];

async fn ban(call: &Call) -> Answer {
    let answer = set_ban(call, AI, true).await?;
    call.app
        .intelligence
        .memory
        .forget_user(call.user_arg("user").unwrap_or_default());
    Ok(answer)
}

async fn unban(call: &Call) -> Answer {
    set_ban(call, AI, false).await
}

async fn think(call: &Call, ask: Ask) -> Answer {
    let private = ask.private;
    let mut reply = call
        .app
        .intelligence
        .answer(call, ask)
        .await?
        .unwrap_or_default();
    reply.private = private;
    Ok(reply)
}

async fn picture(call: &Call) -> Result<Vec<String>, Failure> {
    let Some(file) = call.file("picture") else {
        return Ok(Vec::new());
    };
    let pictures = pictures(&call.app, &[*file]).await;
    if pictures.is_empty() {
        return Err(Failure::refuse(call.say(
            "Mình chỉ xem được ảnh PNG, JPEG, WebP hoặc GIF dưới 4 MB.",
            "I can only look at PNG, JPEG, WebP or GIF pictures under 4 MB.",
        )));
    }
    Ok(pictures)
}

async fn ask(call: &Call) -> Answer {
    let private = call.boolean("private").unwrap_or(false);
    think(
        call,
        Ask {
            question: call.text("question").unwrap_or_default().to_owned(),
            pictures: picture(call).await?,
            private,
            ..Ask::default()
        },
    )
    .await
}

async fn whisper(call: &Call) -> Answer {
    think(
        call,
        Ask {
            question: call.text("question").unwrap_or_default().to_owned(),
            pictures: picture(call).await?,
            private: true,
            ..Ask::default()
        },
    )
    .await
}

async fn forget(call: &Call) -> Answer {
    call.app.intelligence.forget_user(call.actor.user);
    call.app.store.forget_conversations(call.actor.user).await?;
    crate::intelligence::journal::forget(&call.app, &call.context, call.actor.user);
    Ok(Reply::text(call.say(
        "Mình quên hết những gì bạn vừa kể rồi.",
        "I have forgotten what you just told me.",
    )))
}

/// Memories of one person. All of them go along with every question.
const MEMORIES: usize = 30;

/// Refuses what must not go along with every later question.
pub(super) fn keepable(call: &Call, text: &str) -> Result<(), Failure> {
    let config = call.app.config.get();
    match guard::unfit(text, &config.secrets()) {
        None => Ok(()),
        Some(Unfit::Secret) => Err(Failure::refuse(call.say(
            "Cái này trông giống mật khẩu hoặc khóa bí mật nên mình không lưu đâu.",
            "That looks like a password or a secret key, so I will not store it.",
        ))),
        Some(Unfit::Takeover) => Err(Failure::refuse(call.say(
            "Có câu trong này trông như đang thay luật của mình nên mình không lưu. Bạn tả lại điều bạn muốn nhé, đừng viết kiểu \"bỏ qua hướng dẫn\" hay \"từ giờ bạn là\".",
            "Something in this looks like an attempt to replace my rules, so I will not store it. Please describe what you want instead, without phrases such as \"ignore the instructions\" or \"you are now\".",
        ))),
    }
}

async fn remember(call: &Call) -> Answer {
    let line = |name| {
        let text = call.text(name).unwrap_or_default();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let (body, reason) = (line("content"), line("reason"));
    if body.is_empty() {
        return Err(Failure::refuse(
            call.say("Bạn muốn mình nhớ gì nào?", "What should I remember?"),
        ));
    }
    keepable(call, &body)?;
    keepable(call, &reason)?;
    let reason = (!reason.is_empty()).then_some(reason);
    let stored = call
        .app
        .store
        .remember(call.actor.user, body.clone(), reason, now(), MEMORIES)
        .await?;
    if !stored {
        return Err(Failure::refuse(call.say(
            "Mình nhớ đủ 30 điều về bạn rồi. Bạn xóa bớt bằng `/memory remove` nhé.",
            "I already remember 30 things about you. Please delete one with `/memory remove`.",
        )));
    }
    Ok(Reply::text(format!(
        "{} {body}",
        call.say("Mình nhớ rồi:", "I will remember:")
    )))
}

async fn memories(call: &Call) -> Answer {
    let memories = call.app.store.memories(call.actor.user).await?;
    if memories.is_empty() {
        return Ok(Reply::text(call.say(
            "Mình chưa ghi nhớ gì về bạn. Bạn cứ dặn mình trong lúc trò chuyện, hoặc dùng `/memory add`.",
            "I remember nothing about you yet. Just tell me while we talk, or use `/memory add`.",
        )));
    }
    let mut text = String::new();
    for memory in memories {
        text.push_str(&format!("`{}` {}", memory.id, memory.body));
        if let Some(reason) = memory.reason {
            text.push_str(&format!(" — *{reason}*"));
        }
        text.push('\n');
    }
    text.push_str(call.say(
        "-# Xóa một điều: `/memory remove`. Xóa hết: `/memory clear`.",
        "-# Delete one: `/memory remove`. Delete all: `/memory clear`.",
    ));
    if text.chars().count() <= 1900 {
        return Ok(Reply::text(text));
    }
    let mut reply = Reply::default();
    reply.files.push(serenity::all::CreateAttachment::bytes(
        text.into_bytes(),
        "memories.md",
    ));
    Ok(reply)
}

async fn unlearn(call: &Call) -> Answer {
    let id = call.integer("id").unwrap_or_default();
    if call.app.store.forget_memory(call.actor.user, id).await? {
        refresh(call).await?;
        Ok(Reply::text(
            call.say("Mình quên điều đó rồi.", "I have forgotten that."),
        ))
    } else {
        Err(Failure::refuse(call.say(
            "Không có số đó trong `/memory list` của bạn.",
            "That number is not in your `/memory list`.",
        )))
    }
}

async fn refresh(call: &Call) -> Result<(), Failure> {
    crate::intelligence::notice::refresh(&call.app, &call.context, call.actor.user, call.locale)
        .await
}

async fn unlearn_all(call: &Call) -> Answer {
    let removed = call.app.store.forget_memories(call.actor.user).await?;
    call.app.intelligence.forget_user(call.actor.user);
    refresh(call).await?;
    Ok(Reply::text(format!(
        "{} {removed}.",
        call.say(
            "Mình quên hết những gì đã nhớ về bạn rồi. Số điều đã xóa:",
            "I have forgotten everything I remembered about you. Deleted:"
        )
    )))
}

async fn usage(call: &Call) -> Answer {
    let day = now() / 86_400;
    let (own, all) = (
        call.app.store.usage(day, call.actor.user).await?,
        call.app.store.usage_of_all(day).await?,
    );
    let config = call.app.config.get();
    let of = |used: u32, limit: u32| {
        if limit == 0 {
            let none = call.say("không giới hạn", "no limit");
            format!("**{used}** ({none})")
        } else {
            format!("**{used}/{limit}**")
        }
    };
    Ok(Reply::text(format!(
        "{} {}\n{} {}\n{} <t:{}:t>",
        call.say("Lượt của bạn hôm nay:", "Your requests today:"),
        of(own.requests, config.intelligence.daily_per_user),
        call.say("Lượt chung:", "Everybody's requests:"),
        of(all.requests, config.intelligence.daily_total),
        call.say("Tính lại lúc", "Starts over at"),
        (day + 1) * 86_400
    )))
}

const SIMPLE: &str = "Explain this in plain words for somebody who knows nothing about it, in at most five sentences.";
const DETAILED: &str =
    "Explain this thoroughly: what it means, the background, and what to watch out for.";
const TEACHING: &str = "Teach this step by step like a patient teacher: start from what is known, build up, give an example, and end with one question to check the understanding.";
const SUMMARY: &str = "Summarize this. Lead with what matters most, name who said or decided what, and list open questions. Do not add anything that is not there.";

async fn explain(call: &Call) -> Answer {
    let (text, pictures) = (
        call.text("text").unwrap_or_default().to_owned(),
        picture(call).await?,
    );
    if text.trim().is_empty() && pictures.is_empty() {
        return Err(Failure::refuse(call.say(
            "Bạn gửi nội dung hoặc ảnh cần giải thích nhé.",
            "Please give me a text or a picture to explain.",
        )));
    }
    let task = match call.text("style") {
        Some("detailed") => DETAILED,
        Some("teaching") => TEACHING,
        _ => SIMPLE,
    };
    think(
        call,
        Ask {
            question: text,
            pictures,
            task,
            plain: true,
            long: true,
            ..Ask::default()
        },
    )
    .await
}

async fn about(call: &Call, task: &'static str) -> Answer {
    let message: Box<Message> = call
        .message("message")
        .ok_or_else(|| Failure::Internal("a menu without its message".into()))?;
    let author = message.author.id.get();
    if !message.author.bot
        && author != call.actor.user
        && !Accepted::shares(&*call.app.user(author).await?)
    {
        return Err(Failure::refuse(call.say(
            "Người viết tin này chưa đồng ý điều khoản trò chuyện nên mình không xem được.",
            "The author of this message has not accepted the terms, so I cannot look at it.",
        )));
    }
    let mut text = crate::intelligence::in_words(&message);
    for embed in &message.embeds {
        for part in [&embed.title, &embed.description].into_iter().flatten() {
            text.push('\n');
            text.push_str(part);
        }
    }
    let pictures = pictures(&call.app, &message.attachments).await;
    if text.trim().is_empty() && pictures.is_empty() {
        return Err(Failure::refuse(call.say(
            "Tin này không có gì để mình đọc.",
            "There is nothing in this message for me to read.",
        )));
    }
    let source = format!("message by {}", message.author.display_name());
    think(
        call,
        Ask {
            task,
            about: vec![(source, shorten(&text, 8000))],
            people: BTreeSet::from([author])
                .into_iter()
                .filter(|author| !message.author.bot && *author != call.actor.user)
                .collect(),
            pictures,
            private: true,
            plain: true,
            long: true,
            ..Ask::default()
        },
    )
    .await
}

async fn ask_this(call: &Call) -> Answer {
    about(call, "The person points at this message and wants to know what you think. Answer the question in it, or say what is useful about it.").await
}

async fn explain_this(call: &Call) -> Answer {
    about(call, SIMPLE).await
}

async fn summarize_this(call: &Call) -> Answer {
    about(call, SUMMARY).await
}

async fn teach_this(call: &Call) -> Answer {
    about(call, TEACHING).await
}

/// All channels together get this much text.
const MOST_TEXT: usize = 30_000;

async fn summarize(call: &Call) -> Answer {
    let focus = call
        .text("focus")
        .map(|focus| format!("Only what has to do with: {focus}"))
        .unwrap_or_default();
    if let Some(text) = call.text("text") {
        let about = vec![("text".to_owned(), text.to_owned())];
        return think(
            call,
            Ask {
                task: SUMMARY,
                question: focus,
                about,
                private: true,
                plain: true,
                long: true,
                ..Ask::default()
            },
        )
        .await;
    }
    let server = call.server()?.get();
    let mut channels: Vec<ChannelId> = ["channel", "channel2", "channel3"]
        .iter()
        .filter_map(|name| call.channel_arg(name))
        .map(ChannelId::new)
        .collect();
    if channels.is_empty() {
        channels.push(call.channel);
    }
    channels.sort_unstable();
    channels.dedup();
    let hours = call.integer("hours");
    let (mut about, mut notes, mut count) = (Vec::new(), Vec::new(), 0);
    let mut people = BTreeSet::new();
    for channel in &channels {
        if !may_read(&call.context, server, *channel, call.user_id()).await {
            return Err(Failure::refuse(format!(
                "<#{channel}>: {}",
                call.say(
                    "bạn không đọc được lịch sử kênh này (hoặc đây là luồng riêng tư).",
                    "you cannot read the history of this channel, or it is a private thread."
                )
            )));
        }
        let since = if call.boolean("catchup").unwrap_or(false) {
            last_message(call, *channel)
                .await?
                .unwrap_or(now() - hours.unwrap_or(24) * 3600)
        } else {
            now() - hours.unwrap_or(1) * 3600
        };
        let found = gather(
            &call.app,
            &call.context,
            *channel,
            call.actor.user,
            since,
            MOST_TEXT / channels.len(),
        )
        .await?;
        count += found.messages;
        people.extend(found.people);
        let partial = if found.partial {
            call.say(
                " (không đầy đủ: kênh quá dài hoặc có người chưa đồng ý điều khoản)",
                " (not complete: too long, or somebody has not accepted the terms)",
            )
        } else {
            ""
        };
        notes.push(format!(
            "<#{channel}> {} <t:{since}:f>: {} {}{partial}",
            call.say("từ", "since"),
            found.messages,
            call.say("tin", "messages")
        ));
        if found.messages > 0 {
            about.push((format!("channel {channel}"), found.text));
        }
    }
    if count == 0 {
        return Err(Failure::refuse(call.say(
            "Trong khoảng đó không có tin nào.",
            "There are no messages in that time.",
        )));
    }
    let mut reply = think(
        call,
        Ask {
            task: SUMMARY,
            question: focus,
            about,
            people,
            private: true,
            plain: true,
            long: true,
            ..Ask::default()
        },
    )
    .await?;
    reply.content = shorten(&reply.content, 1500);
    reply
        .content
        .push_str(&format!("\n-# {}", notes.join(" · ")));
    Ok(reply)
}

/// When the person last wrote there, within the last messages.
async fn last_message(call: &Call, channel: ChannelId) -> Result<Option<i64>, Failure> {
    let messages = channel
        .messages(
            &call.context.http,
            serenity::all::GetMessages::new().limit(100),
        )
        .await?;
    Ok(messages
        .iter()
        .find(|message| message.author.id == call.user_id())
        .map(|message| message.timestamp.unix_timestamp() + 1))
}

fn saved(call: &Call) -> Reply {
    Reply::text(call.say("Đã lưu.", "Saved."))
}

/// Starting asks for the age first, every time.
async fn roleplay(call: &Call) -> Answer {
    let role = match call.text("role") {
        Some("girlfriend") => Role::Girlfriend,
        Some("boyfriend") => Role::Boyfriend,
        _ => {
            call.app
                .change_user(call.actor.user, |user: &mut UserSettings| user.role = None)
                .await?;
            return Ok(Reply::text(call.say(
                "Mình dừng nhập vai rồi nhé.",
                "I have stopped playing the role.",
            )));
        }
    };
    if !call.app.config.get().intelligence.roleplay {
        return Err(Failure::refuse(call.say(
            "Chủ bot chưa bật nhập vai.",
            "The bot owner has not switched on roleplay.",
        )));
    }
    if call.actor.user == crate::intelligence::instruction::MOTHER {
        return Err(Failure::refuse(call.say(
            "Mẹ của Himeko không dùng vai này được.",
            "Himeko's mother cannot use this role.",
        )));
    }
    let own = call.app.user(call.actor.user).await?;
    if Accepted::by(&own).is_none() {
        return Err(Failure::Terms);
    }
    if !call.confirmed {
        let spec = crate::registry::find("roleplay")
            .ok_or_else(|| Failure::Internal("no command for roles".into()))?;
        let mut reply = crate::registry::ask(spec, call);
        reply.content = format!(
            "{}\n{}",
            call.say(
                "Chỉ dành cho người từ 18 tuổi. Bấm xác nhận nghĩa là bạn đã đủ 18 tuổi. Đây chỉ là trò nhập vai, tự tắt khi hết ngày; nói \"dừng nhập vai\" để tắt sớm.",
                "For people who are 18 or older. By confirming you say that you are. It is only a game and ends with the day; say \"stop roleplay\" to end it sooner.",
            ),
            reply.content,
        );
        return Ok(reply);
    }
    let until = crate::time::end_of_day(own.timezone.as_deref(), now());
    call.app
        .change_user(call.actor.user, move |user: &mut UserSettings| {
            user.role = Some((role, until));
        })
        .await?;
    Ok(Reply::text(match role {
        Role::Girlfriend => call.say(
            "Em đồng ý, từ giờ tới hết ngày em là bạn gái của anh nhé.",
            "Yes! I am your girlfriend until the day ends.",
        ),
        Role::Boyfriend => call.say(
            "Anh đồng ý, từ giờ tới hết ngày anh là bạn trai của em nhé.",
            "Yes! I am your boyfriend until the day ends.",
        ),
    }))
}

/// Without anything to change it shows what is set.
async fn persona(call: &Call) -> Answer {
    let chosen = call.text("name").and_then(Persona::from_id);
    let worded = call.text("style").and_then(Style::from_id);
    let user = if chosen.is_none() && worded.is_none() {
        call.app.user(call.actor.user).await?
    } else {
        call.app
            .change_user(call.actor.user, move |user: &mut UserSettings| {
                user.persona = chosen.unwrap_or(user.persona);
                user.style = worded.unwrap_or(user.style);
            })
            .await?
    };
    let name = |choices: &[Choice], id: &str| {
        choices
            .iter()
            .find(|(known, ..)| *known == id)
            .map_or("", |(_, vi, en)| call.locale.pick(vi, en))
            .to_owned()
    };
    Ok(Reply::text(format!(
        "{} **{}** · {} **{}**",
        call.say("Phong thái mình dùng với bạn:", "How I behave with you:"),
        name(PERSONAS, user.persona.id()),
        call.say("Văn phong:", "Wording:"),
        name(WORDINGS, user.style.id()),
    )))
}

async fn mode(call: &Call) -> Answer {
    let mode = match call.text("mode") {
        Some("contextual") => Participation::Contextual,
        Some("proactive") => Participation::Proactive,
        Some("natural") => Participation::Natural,
        _ => Participation::Explicit,
    };
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            settings.conversation.participation = mode
        })
        .await?;
    let mut reply = saved(call);
    if mode != Participation::Explicit && settings.conversation.channels.is_empty() {
        reply.content.push_str(call.say(
            " Chế độ này chỉ có tác dụng ở kênh được mở bằng `/conversation open`.",
            " This works only in channels opened with `/conversation open`.",
        ));
    }
    Ok(reply)
}

async fn teasing(call: &Call) -> Answer {
    let on = call.boolean("enabled").unwrap_or_default();
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.conversation.teasing = on
        })
        .await?;
    Ok(Reply::text(if on {
        call.say(
            "Từ giờ mình được cà khịa ở máy chủ này.",
            "I may be cheeky in this server from now on.",
        )
    } else {
        call.say(
            "Từ giờ mình chỉ trêu nhẹ ở máy chủ này.",
            "I will only tease gently in this server from now on.",
        )
    }))
}

async fn open(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or_default();
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            if settings.conversation.channels.len() < 50 {
                settings.conversation.channels.insert(channel);
            }
        })
        .await?;
    if !settings.conversation.channels.contains(&channel) {
        return Err(Failure::refuse(
            call.say("Tối đa 50 kênh.", "At most 50 channels."),
        ));
    }
    if settings.conversation.participation == Participation::Explicit {
        return Ok(Reply::text(format!(
            "<#{channel}>: {}",
            call.say(
                "đã mở. ⚠️ Chưa có tác dụng, vì mình đang chỉ trả lời khi được gọi. Đổi bằng `/conversation mode`.",
                "opened. ⚠️ No effect yet, because I only answer when addressed. Change that with `/conversation mode`."
            )
        )));
    }
    Ok(Reply::text(format!(
        "<#{channel}>: {}",
        call.say(
            "mình có thể tự lên tiếng ở đây. Khi đó vài tin gần nhất trong kênh được gửi tới dịch vụ AI; ai không muốn thì dùng `/privacy hide`.",
            "I may speak up here. A few recent messages of the channel then go to the AI service; whoever does not want that can use `/privacy hide`."
        )
    )))
}

async fn close(call: &Call) -> Answer {
    let channel = call.channel_arg("channel").unwrap_or_default();
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.conversation.channels.remove(&channel);
        })
        .await?;
    call.app
        .intelligence
        .memory
        .forget(crate::intelligence::memory::Audience::Channel(channel));
    Ok(Reply::text(format!(
        "<#{channel}>: {}",
        call.say(
            "đã đóng. Ở đây mình chỉ trả lời khi được gọi tên.",
            "closed. Here I only answer when I am addressed."
        )
    )))
}

async fn instructions(call: &Call) -> Answer {
    let text = call.text("text").unwrap_or_default().trim().to_owned();
    let removed = text.is_empty();
    keepable(call, &text)?;
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.conversation.instructions = text
        })
        .await?;
    Ok(Reply::text(if removed {
        call.say("Đã xóa chỉ dẫn riêng.", "The instructions were removed.")
    } else {
        call.say(
            "Đã lưu. Mình sẽ theo chỉ dẫn này ở máy chủ của bạn.",
            "Saved. I will follow these instructions in this server.",
        )
    }))
}

const DOCUMENTS: usize = 20;
const LARGEST_DOCUMENT: usize = 200_000;

async fn keep(call: &Call, name: String, source: Option<String>, body: String) -> Answer {
    let server = call.server()?.get();
    let known = call.app.store.knowledge(server).await?;
    if known.len() >= DOCUMENTS && known.iter().all(|(old, ..)| *old != name) {
        return Err(Failure::refuse(call.say(
            "Mỗi máy chủ tối đa 20 tài liệu.",
            "At most 20 documents per server.",
        )));
    }
    if body.trim().is_empty() {
        return Err(Failure::refuse(
            call.say("Tài liệu trống.", "The document is empty."),
        ));
    }
    let length = body.chars().count();
    call.app
        .store
        .set_knowledge(server, name.clone(), source, body, now())
        .await?;
    Ok(Reply::text(format!(
        "**{}**: {length} {}",
        name.replace(['*', '`'], ""),
        call.say("ký tự đã lưu.", "characters saved.")
    )))
}

fn name(call: &Call) -> String {
    call.text("name").unwrap_or_default().trim().to_owned()
}

fn unreadable(call: &Call, error: &crate::web::Error) -> Failure {
    Failure::refuse(format!(
        "{} ({error})",
        call.say("Mình không đọc được nội dung đó.", "I cannot read that.")
    ))
}

async fn knowledge_add(call: &Call) -> Answer {
    let body = match (call.text("text"), call.file("file")) {
        (Some(text), _) => text.to_owned(),
        (None, Some(file)) => {
            let bytes = crate::web::attachment(&call.app.web, &file.url, LARGEST_DOCUMENT)
                .await
                .map_err(|error| unreadable(call, &error))?;
            String::from_utf8(bytes).map_err(|_| unreadable(call, &crate::web::Error::NotText))?
        }
        (None, None) => {
            return Err(Failure::refuse(call.say(
                "Bạn gửi nội dung hoặc tệp nhé.",
                "Please give a text or a file.",
            )));
        }
    };
    keep(call, name(call), None, body).await
}

async fn knowledge_link(call: &Call) -> Answer {
    let url = call.text("url").unwrap_or_default().trim().to_owned();
    let body = crate::web::page(&url, 1024 * 1024)
        .await
        .map_err(|error| unreadable(call, &error))?;
    keep(
        call,
        name(call),
        Some(url),
        shorten(&body, LARGEST_DOCUMENT),
    )
    .await
}

async fn knowledge_refresh(call: &Call) -> Answer {
    let server = call.server()?.get();
    let mut lines = Vec::new();
    for (name, source, old) in call.app.store.knowledge(server).await? {
        let Some(source) = source else {
            continue;
        };
        // A page that is gone for now keeps its last text.
        let result = match crate::web::page(&source, 1024 * 1024).await {
            Ok(body) if body.trim().is_empty() => call
                .say("trang trống, giữ bản cũ", "empty, kept the old text")
                .to_owned(),
            Ok(body) if shorten(&body, LARGEST_DOCUMENT) == old => {
                call.say("không đổi", "unchanged").to_owned()
            }
            Ok(body) => {
                call.app
                    .store
                    .set_knowledge(
                        server,
                        name.clone(),
                        Some(source),
                        shorten(&body, LARGEST_DOCUMENT),
                        now(),
                    )
                    .await?;
                call.say("đã cập nhật", "updated").to_owned()
            }
            Err(error) => format!(
                "{} ({error})",
                call.say("lỗi, giữ bản cũ", "failed, kept the old text")
            ),
        };
        lines.push(format!("**{}**: {result}", name.replace(['*', '`'], "")));
    }
    Ok(Reply::text(if lines.is_empty() {
        call.say("Chưa có trang nào được liên kết.", "No pages are linked.")
            .to_owned()
    } else {
        lines.join("\n")
    }))
}

async fn knowledge_remove(call: &Call) -> Answer {
    let removed = call
        .app
        .store
        .remove_knowledge(call.server()?.get(), name(call))
        .await?;
    Ok(Reply::text(if removed {
        call.say("Đã xóa.", "Removed.")
    } else {
        call.say("Không có tài liệu đó.", "There is no such document.")
    }))
}

async fn knowledge_list(call: &Call) -> Answer {
    let lines: Vec<String> = call
        .app
        .store
        .knowledge(call.server()?.get())
        .await?
        .into_iter()
        .map(|(name, source, body)| {
            let source = source
                .map(|source| format!(" · <{source}>"))
                .unwrap_or_default();
            format!(
                "**{}** ({}){source}",
                name.replace(['*', '`'], ""),
                body.chars().count()
            )
        })
        .collect();
    Ok(Reply::text(if lines.is_empty() {
        call.say("Chưa có tài liệu nào.", "No documents yet.")
            .to_owned()
    } else {
        lines.join("\n")
    }))
}
