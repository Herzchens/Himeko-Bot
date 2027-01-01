//! Shows the owner in a channel what was talked about, so that they can see where
//! Himeko goes wrong. Private talks stay out of it.

use std::sync::Arc;

use serenity::all::{
    ChannelId, Colour, Context, CreateAllowedMentions, CreateEmbed, CreateEmbedFooter,
    CreateMessage, GetMessages, GuildId, Message, MessageId, Timestamp,
};

use super::harness::shortened;
use crate::app::App;
use crate::call::Call;
use crate::config::ConversationLog;

/// Messages that are looked through when somebody has their talks deleted.
const PAGES: usize = 50;

/// Where to write, if the channel really is on that server.
fn place(app: &App, context: &Context) -> Option<ChannelId> {
    let ConversationLog {
        server_id,
        channel_id,
    } = app.config.get().logging.conversation?;
    let guild = context.cache.guild(GuildId::new(server_id))?;
    let channel = ChannelId::new(channel_id);
    if guild.channels.contains_key(&channel) {
        Some(channel)
    } else {
        tracing::warn!("logging.conversation names a channel that is not on that server");
        None
    }
}

fn mark(user: u64) -> String {
    format!("ID {user} ·")
}

/// Writes down one question with its answer, without keeping anybody waiting.
pub fn write(call: &Call, question: &str, answer: &str, milliseconds: u128) {
    let Some(server) = call.actor.server else {
        return;
    };
    let Some(channel) = place(&call.app, &call.context) else {
        return;
    };
    let config = call.app.config.get();
    let secrets = config.secrets();
    let text = |text: &str, most| match shortened(text, most, &secrets) {
        text if text.trim().is_empty() => "-".to_owned(),
        text => text,
    };
    let name = call
        .context
        .cache
        .guild(GuildId::new(server))
        .map_or_else(|| server.to_string(), |guild| guild.name.clone());
    let embed = CreateEmbed::new()
        .colour(Colour::new(0x00e8_a0bf))
        .author(
            serenity::all::CreateEmbedAuthor::new(call.user.display_name())
                .icon_url(call.user.face()),
        )
        .description(format!(
            "**Hỏi** · <#{}>\n{}\n\n**Himeko**\n{}",
            call.channel,
            text(question, 1000),
            text(answer, 2500)
        ))
        .footer(CreateEmbedFooter::new(format!(
            "{} {name} · {}.{} s",
            mark(call.actor.user),
            milliseconds / 1000,
            milliseconds % 1000 / 100
        )))
        .timestamp(Timestamp::now());
    let http = Arc::clone(&call.context.http);
    tokio::spawn(async move {
        let message = CreateMessage::new()
            .embed(embed)
            .allowed_mentions(CreateAllowedMentions::new());
        if let Err(error) = channel.send_message(&http, message).await {
            tracing::warn!(%error, "cannot write a conversation into its channel");
        }
    });
}

/// Takes away what a person said when they ask for it with `/forget` or
/// `/privacy delete`. Withdrawing from the terms alone leaves it there, as the
/// owner decided.
pub fn forget(app: &App, context: &Context, user: u64) {
    let Some(channel) = place(app, context) else {
        return;
    };
    let me = context.cache.current_user().id;
    let http = Arc::clone(&context.http);
    tokio::spawn(async move {
        let mut before: Option<MessageId> = None;
        for _ in 0..PAGES {
            let mut wanted = GetMessages::new().limit(100);
            if let Some(before) = before {
                wanted = wanted.before(before);
            }
            let found = match channel.messages(&http, wanted).await {
                Ok(found) => found,
                Err(error) => {
                    tracing::warn!(%error, "cannot look through the written conversations");
                    return;
                }
            };
            let Some(last) = found.last() else {
                return;
            };
            before = Some(last.id);
            for message in found
                .iter()
                .filter(|message| message.author.id == me && is_about(message, user))
            {
                if let Err(error) = message.delete(&http).await {
                    tracing::warn!(%error, "cannot delete a written conversation");
                }
            }
        }
    });
}

fn is_about(message: &Message, user: u64) -> bool {
    message.embeds.iter().any(|embed| {
        embed
            .footer
            .as_ref()
            .is_some_and(|footer| footer.text.starts_with(&mark(user)))
    })
}
