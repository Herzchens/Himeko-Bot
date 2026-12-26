//! Tells people in private what Himeko remembered by herself, with buttons to
//! make her forget it.
//!
//! Everybody has one such message. It is changed when there is something new,
//! because Discord notifies about new messages but not about changed ones.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use himeko_core::settings::Locale;
use himeko_store::Memory;
use serenity::all::{
    ButtonStyle, ChannelId, Context, CreateActionRow, CreateButton, EditMessage, MessageId, UserId,
};

use crate::app::App;
use crate::call::{Failure, Reply, shorten};

const BUTTON: &str = "memory:forget:";
/// Buttons in one row.
const SHOWN: usize = 5;
const PEOPLE: usize = 1000;

#[derive(Default)]
pub struct Notices(Mutex<HashMap<u64, (ChannelId, MessageId)>>);

impl Notices {
    fn get(&self, user: u64) -> Option<(ChannelId, MessageId)> {
        let sent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sent.get(&user).copied()
    }

    fn set(&self, user: u64, place: (ChannelId, MessageId)) {
        let mut sent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if sent.len() >= PEOPLE {
            sent.clear();
        }
        sent.insert(user, place);
    }
}

/// Returns whether the person could be reached.
pub async fn tell(
    app: &App,
    context: &Context,
    user: u64,
    locale: Locale,
) -> Result<bool, Failure> {
    let list = listing(&app.store.memories(user).await?, locale);
    let notices = &app.intelligence.notices;
    // It may have been deleted. Then there is a new one.
    if change(app, context, user, &list).await {
        return Ok(true);
    }
    let sent = async {
        let direct = UserId::new(user).create_dm_channel(&context.http).await?;
        direct
            .id
            .send_message(&context.http, crate::gateway::message(list))
            .await
    };
    match sent.await {
        Ok(message) => {
            notices.set(user, (message.channel_id, message.id));
            Ok(true)
        }
        Err(error) => {
            tracing::debug!(%error, "cannot tell somebody in private what was remembered");
            Ok(false)
        }
    }
}

async fn change(app: &App, context: &Context, user: u64, list: &Reply) -> bool {
    let Some((channel, message)) = app.intelligence.notices.get(user) else {
        return false;
    };
    let edit = EditMessage::new()
        .content(list.content.clone())
        .components(list.rows.clone());
    channel
        .edit_message(&context.http, message, edit)
        .await
        .is_ok()
}

/// After something was forgotten in another way, the message must not go on
/// showing it. Nobody gets a new message for that.
pub async fn refresh(
    app: &App,
    context: &Context,
    user: u64,
    locale: Locale,
) -> Result<(), Failure> {
    let list = listing(&app.store.memories(user).await?, locale);
    change(app, context, user, &list).await;
    Ok(())
}

/// Forgets what a button stands for. Only one's own can be deleted, whoever
/// clicks. Nothing, if the button is another one.
pub async fn press(
    app: &App,
    user: u64,
    locale: Locale,
    id: &str,
) -> Result<Option<Reply>, Failure> {
    let Some(memory) = id.strip_prefix(BUTTON).and_then(|id| id.parse().ok()) else {
        return Ok(None);
    };
    // Gone already is as good.
    app.store.forget_memory(user, memory).await?;
    Ok(Some(listing(&app.store.memories(user).await?, locale)))
}

/// The newest memories, each with its button.
fn listing(memories: &[Memory], locale: Locale) -> Reply {
    if memories.is_empty() {
        return Reply::text(locale.pick(
            "Mình không còn nhớ điều gì về bạn.",
            "I remember nothing about you anymore.",
        ));
    }
    let newest = &memories[memories.len().saturating_sub(SHOWN)..];
    let mut text = locale
        .pick(
            "Những điều gần đây mình ghi nhớ về bạn. Bấm nút để mình quên điều đó:",
            "What I remembered about you lately. Press a button to make me forget it:",
        )
        .to_owned();
    for memory in newest {
        text.push_str(&format!("\n`{}` {}", memory.id, shorten(&memory.body, 300)));
    }
    text.push_str(locale.pick(
        "\n-# Mình sẽ cập nhật vào chính tin này thay vì nhắn thêm. Xem tất cả: `/memory list`.",
        "\n-# I update this message instead of sending more. See everything: `/memory list`.",
    ));
    let buttons = newest
        .iter()
        .map(|memory| {
            CreateButton::new(format!("{BUTTON}{}", memory.id))
                .label(format!("{} {}", locale.pick("Quên", "Forget"), memory.id))
                .style(ButtonStyle::Secondary)
        })
        .collect();
    Reply::text(text).row(CreateActionRow::Buttons(buttons))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_memories_can_be_forgotten() {
        let memories: Vec<Memory> = (1..=7)
            .map(|id| Memory {
                id,
                body: "x".repeat(300),
                reason: None,
            })
            .collect();
        let reply = listing(&memories, Locale::Vi);
        assert!(!reply.content.contains("`2`") && reply.content.contains("`7`"));
        assert!(reply.content.chars().count() < 2000);
        let rows = serde_json::to_string(&reply.rows).unwrap();
        assert_eq!(rows.matches(BUTTON).count(), SHOWN);
        assert!(rows.contains("memory:forget:7\""));
        assert!(listing(&[], Locale::En).rows.is_empty());
    }
}
