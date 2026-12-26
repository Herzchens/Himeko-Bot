//! The log, and a copy of what matters in a private Discord channel.
//!
//! The terminal or journal stays the primary log. The webhook gets warnings
//! and errors of the bot itself, never messages people wrote.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::sync::mpsc;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::app::Snapshot;
use crate::config::{Config, Severity};

const QUEUE: usize = 256;
static SENT: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static QUEUED: OnceLock<mpsc::Sender<Message>> = OnceLock::new();

/// Delivered and dropped lines.
pub fn state() -> (u64, u64) {
    (SENT.load(Relaxed), DROPPED.load(Relaxed))
}

enum Message {
    Line(String),
    Flush(tokio::sync::oneshot::Sender<()>),
}

struct Webhook {
    queue: mpsc::Sender<Message>,
    config: Arc<Snapshot<Config>>,
}

impl<S: Subscriber> Layer<S> for Webhook {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let data = event.metadata();
        // Only the bot's own events, and never those of the delivery itself.
        if !data.target().starts_with("himeko") || data.target() == module_path!() {
            return;
        }
        let config = self.config.get();
        if config.logging.webhook_url.is_empty()
            || !passes(*data.level(), config.logging.webhook_level)
        {
            return;
        }
        let mut text = Text::default();
        event.record(&mut text);
        let line = format!(
            "**{}** `{}` {}{}",
            data.level(),
            data.target(),
            text.message,
            text.fields
        );
        if self
            .queue
            .try_send(Message::Line(redact(&line, &config)))
            .is_err()
        {
            DROPPED.fetch_add(1, Relaxed);
        }
    }
}

fn passes(level: Level, wanted: Severity) -> bool {
    level
        <= match wanted {
            Severity::Info => Level::INFO,
            Severity::Warn => Level::WARN,
            Severity::Error => Level::ERROR,
        }
}

#[derive(Default)]
struct Text {
    message: String,
    fields: String,
}

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = if field.name() == "message" {
            write!(self.message, "{value:?}")
        } else {
            write!(self.fields, " {}={value:?}", field.name())
        };
    }
}

/// Takes out the secrets of the configuration, and queries of addresses, which
/// may be signed.
fn redact(text: &str, config: &Config) -> String {
    let mut text = text.to_owned();
    for secret in [
        &config.bot.token,
        &config.intelligence.api_token,
        &config.logging.webhook_url,
    ] {
        if !secret.is_empty() {
            text = text.replace(secret.expose(), "(secret)");
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut in_address = false;
    let mut in_query = false;
    for (at, c) in text.char_indices() {
        if text[at..].starts_with("http://") || text[at..].starts_with("https://") {
            in_address = true;
            in_query = false;
        }
        if c.is_whitespace() || matches!(c, '"' | ')' | '>' | '`') {
            in_address = false;
            in_query = false;
        }
        if !in_query {
            out.push(c);
        }
        if in_address && c == '?' && !in_query {
            in_query = true;
            out.push('…');
        }
    }
    out
}

pub fn start(config: Arc<Snapshot<Config>>) {
    let (queue, lines) = mpsc::channel(QUEUE);
    let _ = QUEUED.set(queue.clone());
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "warn,himeko_bot=info,himeko_store=info".into());
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .with(Webhook {
            queue,
            config: Arc::clone(&config),
        })
        .init();
    tokio::spawn(deliver(lines, config));
}

/// Gives what is queued a short time to be sent.
pub async fn flush() {
    let (done, sent) = tokio::sync::oneshot::channel();
    if let Some(queue) = QUEUED.get()
        && queue.try_send(Message::Flush(done)).is_ok()
    {
        let _ = tokio::time::timeout(Duration::from_secs(3), sent).await;
    }
}

async fn deliver(mut lines: mpsc::Receiver<Message>, config: Arc<Snapshot<Config>>) {
    crate::ensure_crypto_provider();
    let web = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    while let Some(first) = lines.recv().await {
        let mut batch = String::new();
        let mut count = 0;
        let mut waiting = Vec::new();
        let mut next = Some(first);
        // What comes together is sent together.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            match next.take() {
                Some(Message::Line(line)) => {
                    count += 1;
                    let line = crate::call::shorten(&line, 600);
                    batch.push_str(&line);
                    batch.push('\n');
                }
                Some(Message::Flush(done)) => {
                    waiting.push(done);
                    break;
                }
                None => break,
            }
            if batch.chars().count() > 1300 {
                break;
            }
            next = tokio::time::timeout_at(deadline, lines.recv())
                .await
                .ok()
                .flatten();
        }
        if count > 0 {
            let sent = send(&web, &config, &batch).await;
            if sent { &SENT } else { &DROPPED }.fetch_add(count, Relaxed);
        }
        for done in waiting {
            let _ = done.send(());
        }
    }
}

async fn send(web: &reqwest::Client, config: &Snapshot<Config>, text: &str) -> bool {
    let body = serde_json::json!({ "content": text, "allowed_mentions": { "parse": [] } });
    for attempt in 0..4_u32 {
        // Read every time: a reload may have replaced it.
        let address = config.get().logging.webhook_url.clone();
        if address.is_empty() {
            return false;
        }
        let wait = match web.post(address.expose()).json(&body).send().await {
            Ok(answer) if answer.status().is_success() => return true,
            Ok(answer) if answer.status().as_u16() == 429 => {
                let after = answer
                    .headers()
                    .get("retry-after")
                    .and_then(|value| value.to_str().ok()?.parse().ok());
                after.unwrap_or(5_u64).min(60)
            }
            // Deleted or not allowed: trying again cannot help.
            Ok(answer) if answer.status().is_client_error() => {
                tracing::warn!(
                    status = answer.status().as_u16(),
                    "the log webhook refuses messages"
                );
                return false;
            }
            _ => 2_u64.pow(attempt),
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_signed_addresses_are_taken_out() {
        let config = Config::parse(
            "bot: {token: aa.bb.cc, owner_id: 1}\nlogging: {webhook_url: 'https://discord.com/api/webhooks/1/hush'}\n",
        )
        .unwrap();
        let line = "failed aa.bb.cc at https://cdn.discordapp.com/a.png?ex=1&hm=2 (https://discord.com/api/webhooks/1/hush) why?";
        let clean = redact(line, &config);
        assert_eq!(
            clean,
            "failed (secret) at https://cdn.discordapp.com/a.png?… ((secret)) why?"
        );
    }

    #[test]
    fn levels_are_compared_the_right_way() {
        assert!(passes(Level::ERROR, Severity::Warn) && passes(Level::WARN, Severity::Warn));
        assert!(!passes(Level::INFO, Severity::Warn) && passes(Level::INFO, Severity::Info));
    }
}
