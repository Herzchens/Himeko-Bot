//! One use of a command, whether typed, clicked or proposed by the model.

use std::collections::BTreeMap;
use std::sync::Arc;

use himeko_core::address::{self, Pair};
use himeko_core::policy::Actor;
use himeko_core::settings::{Locale, ServerSettings};
use serenity::all::{
    Attachment, ChannelId, Context, CreateActionRow, CreateAllowedMentions, CreateAttachment,
    CreateEmbed, GuildId, Message, User, UserId,
};

use crate::app::App;

#[derive(Debug, Clone)]
pub enum Arg {
    Text(String),
    Integer(i64),
    Boolean(bool),
    User(u64),
    Role(u64),
    Channel(u64),
    File(Box<Attachment>),
    Message(Box<Message>),
}

pub type Args = BTreeMap<String, Arg>;

pub struct Call {
    pub app: Arc<App>,
    pub context: Context,
    pub actor: Actor,
    pub user: User,
    pub channel: ChannelId,
    pub locale: Locale,
    pub args: Args,
    /// The person already saw and confirmed exactly these arguments.
    pub confirmed: bool,
    /// The words for "I" and "you" that the two agreed on.
    pub address: Option<Pair>,
}

macro_rules! argument {
    ($name:ident, $variant:ident, $type:ty) => {
        pub fn $name(&self, name: &str) -> Option<$type> {
            match self.args.get(name)? {
                Arg::$variant(value) => Some(value.to_owned()),
                _ => None,
            }
        }
    };
}

impl Call {
    argument!(integer, Integer, i64);
    argument!(boolean, Boolean, bool);
    argument!(user_arg, User, u64);
    argument!(role, Role, u64);
    argument!(channel_arg, Channel, u64);
    argument!(file, File, Box<Attachment>);
    argument!(message, Message, Box<Message>);

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.args.get(name)? {
            Arg::Text(value) => Some(value),
            _ => None,
        }
    }

    pub const fn say<'a>(&self, vi: &'a str, en: &'a str) -> &'a str {
        self.locale.pick(vi, en)
    }

    /// The same call for a person who is spoken to in other words.
    /// The same person asks for something else.
    pub fn with(&self, args: Args) -> Self {
        Self {
            app: Arc::clone(&self.app),
            context: self.context.clone(),
            actor: self.actor.clone(),
            address: self.address,
            user: self.user.clone(),
            channel: self.channel,
            locale: self.locale,
            args,
            confirmed: false,
        }
    }

    pub fn addressed(&self, address: Option<Pair>) -> Self {
        Self {
            app: Arc::clone(&self.app),
            context: self.context.clone(),
            actor: self.actor.clone(),
            user: self.user.clone(),
            channel: self.channel,
            locale: self.locale,
            args: self.args.clone(),
            confirmed: self.confirmed,
            address,
        }
    }

    /// [`Self::say`] in the words that the two agreed on.
    pub fn say_to(&self, vi: &str, en: &str) -> String {
        self.in_their_words(self.say(vi, en))
    }

    /// Only for sentences of the bot itself.
    pub fn in_their_words(&self, text: &str) -> String {
        match self.address {
            Some(pair) if self.locale == Locale::Vi => address::reworded(text, pair),
            _ => text.to_owned(),
        }
    }

    /// The server's ID. Commands that need one are marked so in the registry.
    pub fn server(&self) -> Result<GuildId, Failure> {
        self.actor.server.map(GuildId::new).ok_or_else(|| {
            Failure::refuse(self.say(
                "Lệnh này chỉ dùng được trong máy chủ.",
                "This command only works in a server.",
            ))
        })
    }

    pub async fn settings(&self) -> Result<Arc<ServerSettings>, Failure> {
        match self.actor.server {
            Some(server) => Ok(self.app.server(server).await?),
            None => Ok(Arc::default()),
        }
    }

    pub const fn user_id(&self) -> UserId {
        self.user.id
    }

    pub fn is_owner(&self) -> bool {
        self.app.policy.get().is_owner(self.actor.user)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// Said to the user as it is.
    #[error("{0}")]
    Refused(String),
    #[error("the AI terms are not accepted yet")]
    Terms,
    #[error("Discord: {0}")]
    Discord(Box<serenity::Error>),
    #[error("{0}")]
    Store(#[from] himeko_store::Error),
    #[error("{0}")]
    Internal(String),
}

impl From<serenity::Error> for Failure {
    fn from(error: serenity::Error) -> Self {
        Self::Discord(Box::new(error))
    }
}

impl Failure {
    pub fn refuse(why: impl Into<String>) -> Self {
        Self::Refused(why.into())
    }

    /// Whether nothing is broken and the person only has to know why.
    pub const fn is_refusal(&self) -> bool {
        matches!(self, Self::Refused(_) | Self::Terms)
    }

    pub fn reply(&self, locale: Locale) -> Reply {
        match self {
            Self::Terms => crate::intelligence::terms::show(locale, false),
            _ => Reply::text(self.text(locale)),
        }
    }

    /// What the user reads. The cause goes to the log only.
    pub fn text(&self, locale: Locale) -> String {
        match self {
            Self::Refused(why) => why.clone(),
            Self::Terms => locale
                .pick(
                    "Bạn cần đồng ý điều khoản AI trước: `/privacy terms`.",
                    "Please accept the AI terms first: `/privacy terms`.",
                )
                .to_owned(),
            Self::Discord(_) => locale
                .pick(
                    "Discord từ chối thao tác này. Hãy kiểm tra quyền của mình trong kênh rồi thử lại nhé.",
                    "Discord refused this. Please check my permissions in this channel and try again.",
                )
                .to_owned(),
            Self::Store(_) | Self::Internal(_) => locale
                .pick(
                    "Mình gặp lỗi bên trong nên chưa làm được. Chủ bot đã được báo.",
                    "Something went wrong on my side. The bot owner has been told.",
                )
                .to_owned(),
        }
    }
}

#[derive(Default)]
pub struct Reply {
    pub content: String,
    pub embeds: Vec<CreateEmbed>,
    pub rows: Vec<CreateActionRow>,
    pub files: Vec<CreateAttachment>,
    /// Seen only by whoever asked.
    pub private: bool,
    /// People the message may notify. Nobody else ever is.
    pub mentions: Vec<UserId>,
}

impl Reply {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            ..Self::default()
        }
    }

    pub fn embed(embed: CreateEmbed) -> Self {
        Self {
            embeds: vec![embed],
            ..Self::default()
        }
    }

    #[must_use]
    pub fn private(mut self) -> Self {
        self.private = true;
        self
    }

    #[must_use]
    pub fn row(mut self, row: CreateActionRow) -> Self {
        self.rows.push(row);
        self
    }

    #[must_use]
    pub fn file(mut self, name: &str, text: impl Into<Vec<u8>>) -> Self {
        self.files.push(CreateAttachment::bytes(text.into(), name));
        self
    }

    pub fn allowed(&self) -> CreateAllowedMentions {
        CreateAllowedMentions::new().users(self.mentions.clone())
    }
}

pub type Answer = Result<Reply, Failure>;

/// Cuts at a character, marked, for places where Discord sets the limit.
/// Like [`shorten`], but ends a code block that is cut.
pub fn shorten_markdown(text: &str, limit: usize) -> String {
    let short = shorten(text, limit.saturating_sub(4));
    if short.matches("```").count() % 2 == 1 {
        short + "\n```"
    } else {
        short
    }
}

pub fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(limit.saturating_sub(1)).collect();
    short.push('…');
    short
}
/// What somebody listed: separated by `|`, or else by commas and lines.
pub fn pieces(text: &str) -> Vec<String> {
    let signs: &[char] = if text.contains('|') {
        &['|', '\n']
    } else {
        &[',', ';', '\n']
    };
    text.split(signs)
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_read_as_people_write_them() {
        for text in ["phở | bún|cơm", "phở, bún, cơm,", "phở\nbún\ncơm"] {
            assert_eq!(pieces(text), ["phở", "bún", "cơm"], "{text}");
        }
        assert_eq!(pieces("1,5 lít | 2 lít"), ["1,5 lít", "2 lít"]);
    }
}
