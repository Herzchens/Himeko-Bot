//! What people agree to before anything of theirs goes to an AI service.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use himeko_core::settings::{Locale, UserSettings};
use serenity::all::{ButtonStyle, CreateActionRow, CreateButton, CreateEmbed};

use crate::app::App;
use crate::call::{Failure, Reply};

/// Goes up whenever the text below changes in meaning, such as with another
/// provider. Everybody is asked again then.
pub const VERSION: u32 = 3;

/// Proof that somebody accepted the present terms. The model cannot be asked
/// without one, so no way to it can forget to check.
#[derive(Debug, Clone, Copy)]
pub struct Accepted(());

impl Accepted {
    pub fn by(user: &UserSettings) -> Option<Self> {
        (user.terms == VERSION).then_some(Self(()))
    }

    /// Whether what somebody wrote may go along with the question of another
    /// person: they accepted the terms and do not hide.
    pub fn shares(user: &UserSettings) -> bool {
        Self::by(user).is_some() && !user.private
    }

    #[cfg(test)]
    pub const fn for_tests() -> Self {
        Self(())
    }
}

/// The terms, with buttons that work for whoever clicks them.
pub fn show(locale: Locale, accepted: bool) -> Reply {
    let text = locale.pick(
        "• Nội dung cuộc trò chuyện của bạn sẽ được gửi tới dịch vụ AI bên ngoài và sử dụng để huấn luyện, cải thiện dịch vụ và cá nhân hóa trải nghiệm.\n\
        • Khi cần, tin nhắn liên quan trong kênh và tài liệu của máy chủ cũng được gửi kèm. Ai không muốn thì dùng `/privacy hide`.\n\
        • Vui lòng đừng nhắn thông tin đăng nhập hay thông tin tài khoản khi đang giao tiếp với mình. Mình có bộ xử lý trường hợp này nhưng không thể lọc hết được.\n\
        • Những điều bạn dặn mình ghi nhớ được lưu lại và gửi kèm khi bạn trò chuyện. Xem hoặc xóa bằng `/memory list`.\n\
        • Mình có thể mắc sai sót, hãy kiểm tra lại.\n\n\
        Bạn có thể rút lại bất cứ lúc nào bằng lệnh `/privacy terms`.",
        "• What you say in our conversations will be sent to external AI services and used for training, to improve the service and to personalize your experience.\n\
        • If they are needed, related messages of the channel and documents of the server are sent along. Whoever does not want that can use `/privacy hide`.\n\
        • Please do not send login or account details while talking with me. I have a filter for that, but it cannot catch everything.\n\
        • What you ask me to remember is stored and sent along when you talk with me. See or delete it with `/memory list`.\n\
        • I can make mistakes, so please check what I say.\n\n\
        You can withdraw at any time with `/privacy terms`.",
    );
    let button = |action: &str, label: &str, style| {
        CreateButton::new(format!("terms:{action}:{VERSION}"))
            .label(label)
            .style(style)
    };
    let mut reply = Reply::embed(
        CreateEmbed::new()
            .title(locale.pick(
                "Điều khoản khi trò chuyện với Himeko",
                "Terms for talking with Himeko",
            ))
            .description(text),
    );
    let buttons = if accepted {
        reply.content = locale
            .pick("Bạn đã đồng ý rồi nhé.", "You are all set.")
            .to_owned();
        vec![button(
            "no",
            locale.pick("Rút lại", "Withdraw"),
            ButtonStyle::Secondary,
        )]
    } else {
        vec![
            button("yes", locale.pick("Đồng ý", "Accept"), ButtonStyle::Success),
            button(
                "no",
                locale.pick("Để sau", "Not now"),
                ButtonStyle::Secondary,
            ),
        ]
    };
    reply.rows = vec![CreateActionRow::Buttons(buttons)];
    reply
}

#[derive(Debug, PartialEq, Eq)]
enum Click {
    Accept,
    Withdraw,
    /// Accepts terms that are no longer the present ones.
    Outdated,
}

fn read(custom_id: &str) -> Option<Click> {
    let mut parts = custom_id.strip_prefix("terms:")?.split(':');
    match (parts.next()?, parts.next()?.parse::<u32>().ok()) {
        ("no", _) => Some(Click::Withdraw),
        ("yes", Some(VERSION)) => Some(Click::Accept),
        ("yes", _) => Some(Click::Outdated),
        _ => None,
    }
}

pub struct Pressed {
    pub reply: Reply,
    pub accepted: bool,
}

/// A click below the terms. It only ever concerns whoever clicked. `waiting` if
/// their question is answered right after.
pub async fn press(
    app: &App,
    user: u64,
    locale: Locale,
    custom_id: &str,
    waiting: bool,
) -> Result<Option<Pressed>, Failure> {
    let Some(click) = read(custom_id) else {
        return Ok(None);
    };
    let mut accepted = false;
    let text = match click {
        Click::Outdated => {
            return Ok(Some(Pressed {
                reply: show(locale, false).private(),
                accepted: false,
            }));
        }
        Click::Accept => {
            // Of two clicks at once only the first counts.
            let first = Arc::new(AtomicBool::new(false));
            let changed = Arc::clone(&first);
            app.change_user(user, move |user| {
                changed.store(user.terms != VERSION, Relaxed);
                user.terms = VERSION;
            })
            .await?;
            accepted = first.load(Relaxed);
            if !accepted {
                locale.pick(
                    "Bạn đã đồng ý rồi. Nhắn lại câu hỏi cho mình nhé.",
                    "You already accepted. Please ask me again.",
                )
            } else if waiting {
                locale.pick(
                    "Cảm ơn bạn! Để mình trả lời câu lúc nãy nhé.",
                    "Thank you! Let me answer your question.",
                )
            } else {
                locale.pick(
                    "Xong rồi! Từ giờ bạn cứ nhắc tên mình hoặc dùng `/ask` để trò chuyện nhé.",
                    "All set! Mention me or use `/ask` whenever you want to talk.",
                )
            }
        }
        Click::Withdraw => {
            let accepted = app.user(user).await?.terms != 0;
            app.change_user(user, |user| user.terms = 0).await?;
            app.intelligence.memory.forget_user(user);
            app.store.forget_conversations(user).await?;
            if accepted {
                locale.pick(
                    "Mình đã rút lại đồng ý và quên những gì bạn vừa kể. Đổi ý thì dùng `/privacy terms` nhé. Những điều bạn dặn mình nhớ vẫn còn, xóa bằng `/memory clear`.",
                    "I withdrew your consent and forgot what you just told me. If you change your mind, use `/privacy terms`. What you asked me to remember is still there; `/memory clear` deletes it.",
                )
            } else {
                locale.pick(
                    "Không sao cả! Khi nào muốn trò chuyện, bạn dùng `/privacy terms` nhé.",
                    "No problem! Use `/privacy terms` whenever you want to talk.",
                )
            }
        }
    };
    Ok(Some(Pressed {
        reply: Reply::text(text).private(),
        accepted,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_of_people_who_agreed_go_along() {
        let user = |terms, private| UserSettings {
            terms,
            private,
            ..UserSettings::default()
        };
        assert!(Accepted::shares(&user(VERSION, false)));
        for other in [
            user(0, false),
            user(VERSION - 1, false),
            user(VERSION, true),
        ] {
            assert!(!Accepted::shares(&other));
        }
    }

    #[test]
    fn only_the_present_terms_count() {
        let user = |terms| UserSettings {
            terms,
            ..UserSettings::default()
        };
        assert!(Accepted::by(&UserSettings::default()).is_none());
        assert!(Accepted::by(&user(VERSION)).is_some());
        assert!(Accepted::by(&user(VERSION + 1)).is_none());
        assert!(Accepted::by(&user(VERSION - 1)).is_none());
        // Seeing the former notice was not consent.
        let former: UserSettings = serde_json::from_str(r#"{"informed": true}"#).unwrap();
        assert!(Accepted::by(&former).is_none());
    }

    /// To people there is only Himeko.
    #[test]
    fn the_terms_name_no_provider() {
        for locale in [Locale::Vi, Locale::En] {
            let shown = format!("{:?}", show(locale, false).embeds).to_lowercase();
            for name in ["cloudflare", "gemma", "kado", "vireonix", "groq"] {
                assert!(!shown.contains(name), "{name}");
            }
        }
    }

    #[test]
    fn a_button_accepts_only_the_terms_above_it() {
        assert_eq!(read(&format!("terms:yes:{VERSION}")), Some(Click::Accept));
        assert_eq!(read("terms:yes:0"), Some(Click::Outdated));
        assert_eq!(read("terms:yes:x"), Some(Click::Outdated));
        assert_eq!(read("terms:no:0"), Some(Click::Withdraw));
        for other in ["terms", "terms:maybe:1", "terms:yes", "poll:1:yes"] {
            assert_eq!(read(other), None, "{other}");
        }
    }
}
