//! What people agree to before anything of theirs goes to an AI service.

use himeko_core::settings::{Locale, UserSettings};
use serenity::all::{ButtonStyle, CreateActionRow, CreateButton, CreateEmbed};

use crate::app::App;
use crate::call::{Failure, Reply};

/// Goes up whenever the text below changes in meaning, such as with another
/// provider. Everybody is asked again then.
pub const VERSION: u32 = 1;

/// Proof that somebody accepted the present terms. The model cannot be asked
/// without one, so no way to it can forget to check.
#[derive(Debug, Clone, Copy)]
pub struct Accepted(());

impl Accepted {
    pub fn by(user: &UserSettings) -> Option<Self> {
        (user.terms == VERSION).then_some(Self(()))
    }

    #[cfg(test)]
    pub const fn for_tests() -> Self {
        Self(())
    }
}

/// The terms, with buttons that work for whoever clicks them.
pub fn show(locale: Locale) -> Reply {
    let text = locale.pick(
        "Trước khi trò chuyện với mình, bạn đọc qua nhé:\n\
        • Câu hỏi, ảnh bạn gửi kèm và vài câu vừa nói với mình được gửi tới dịch vụ AI bên ngoài là **Cloudflare Workers AI** để viết câu trả lời.\n\
        • Khi cần, tin nhắn liên quan trong kênh và tài liệu của máy chủ cũng được gửi kèm. Ai không muốn thì dùng `/privacy hide`.\n\
        • Mình cố bỏ mật khẩu và khóa bí mật trước khi gửi nhưng không nhận ra được hết, và không đọc được chữ trong ảnh. Đừng gửi thông tin nhạy cảm.\n\
        • AI có thể trả lời sai. Hãy tự kiểm tra những chuyện quan trọng.\n\
        • Miễn phí, có giới hạn mỗi ngày.\n\n\
        Bạn rút lại bất cứ lúc nào bằng `/privacy terms`. Chưa đồng ý thì mình không gửi gì đi.",
        "Before you talk with me, please read this:\n\
        • Your question, the pictures you attach and what we just talked about go to an external AI service, **Cloudflare Workers AI**, which writes the answer.\n\
        • If they are needed, related messages of the channel and documents of the server go along. Whoever does not want that can use `/privacy hide`.\n\
        • I try to take out passwords and secret keys first, but I do not recognize all of them and cannot read text in pictures. Please send nothing sensitive.\n\
        • AI can be wrong. Check for yourself whatever matters.\n\
        • It is free, with a daily limit.\n\n\
        You can withdraw at any time with `/privacy terms`. Until you accept, I send nothing.",
    );
    let button = |action: &str, label: &str, style| {
        CreateButton::new(format!("terms:{action}:{VERSION}"))
            .label(label)
            .style(style)
    };
    let mut reply = Reply::embed(
        CreateEmbed::new()
            .title(locale.pick("Điều khoản dùng AI", "Terms for using AI"))
            .description(text),
    );
    reply.rows = vec![CreateActionRow::Buttons(vec![
        button("yes", locale.pick("Đồng ý", "Accept"), ButtonStyle::Success),
        button(
            "no",
            locale.pick("Không / Rút lại", "No / Withdraw"),
            ButtonStyle::Secondary,
        ),
    ])];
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

/// A click below the terms. It only ever concerns whoever clicked.
pub async fn press(
    app: &App,
    user: u64,
    locale: Locale,
    custom_id: &str,
) -> Result<Option<Reply>, Failure> {
    let Some(click) = read(custom_id) else {
        return Ok(None);
    };
    let text = match click {
        Click::Outdated => return Ok(Some(show(locale).private())),
        Click::Accept => {
            app.change_user(user, |user| user.terms = VERSION).await?;
            locale.pick(
                "Cảm ơn bạn! Giờ bạn hỏi lại mình câu lúc nãy nhé.",
                "Thank you! Now ask me again.",
            )
        }
        Click::Withdraw => {
            app.change_user(user, |user| user.terms = 0).await?;
            app.intelligence.memory.forget_user(user);
            locale.pick(
                "Đã ghi nhận. Mình không gửi câu hỏi nào của bạn cho AI và đã quên những gì bạn vừa nói với mình.",
                "Noted. I send none of your questions to the AI, and I forgot what you just told me.",
            )
        }
    };
    Ok(Some(Reply::text(text).private()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
