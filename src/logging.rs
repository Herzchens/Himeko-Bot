//! The log, and a copy of what matters in a private Discord channel.
//!
//! The terminal or journal stays the primary log. The webhook gets warnings
//! and errors of the bot itself, and what an owner wants to know in any case
//! ([`EVENTS`]), never messages people wrote.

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
use crate::call::shorten;
use crate::config::{Config, Logging, ModuleLevel, Severity};

/// Target of starts, stops, reloads and changes of who may do what.
pub const EVENTS: &str = "himeko_bot::events";

const QUEUE: usize = 256;
static SENT: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static QUEUED: OnceLock<mpsc::Sender<Message>> = OnceLock::new();

/// Delivered and dropped lines.
pub fn state() -> (u64, u64) {
    (SENT.load(Relaxed), DROPPED.load(Relaxed))
}

enum Message {
    Entry(Entry),
    Flush(tokio::sync::oneshot::Sender<()>),
}

/// One logged event, already without secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    level: Level,
    target: &'static str,
    message: String,
    fields: Vec<(&'static str, String)>,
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
            || !passes(data.target(), *data.level(), &config.logging)
        {
            return;
        }
        let mut text = Text::default();
        event.record(&mut text);
        let entry = Entry {
            level: *data.level(),
            target: data.target(),
            message: redact(&text.message, &config),
            fields: text
                .fields
                .into_iter()
                .map(|(name, value)| (name, redact(&value, &config)))
                .collect(),
        };
        if self.queue.try_send(Message::Entry(entry)).is_err() {
            DROPPED.fetch_add(1, Relaxed);
        }
    }
}

/// The part of the bot an entry comes from.
fn module(target: &str) -> &str {
    let inner = target.strip_prefix("himeko_bot::").unwrap_or("app");
    inner.split("::").next().unwrap_or(inner)
}

fn passes(target: &str, level: Level, wanted: &Logging) -> bool {
    let most = match wanted.webhook_modules.get(module(target)) {
        Some(ModuleLevel::Off) => return false,
        Some(ModuleLevel::Info) => Level::INFO,
        Some(ModuleLevel::Warn) => Level::WARN,
        Some(ModuleLevel::Error) => Level::ERROR,
        None if target == EVENTS => Level::INFO,
        None => match wanted.webhook_level {
            Severity::Info => Level::INFO,
            Severity::Warn => Level::WARN,
            Severity::Error => Level::ERROR,
        },
    };
    level <= most
}

#[derive(Default)]
struct Text {
    message: String,
    fields: Vec<(&'static str, String)>,
}

impl Visit for Text {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            value.clone_into(&mut self.message);
        } else {
            self.fields.push((field.name(), value.to_owned()));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
}

/// Different entries in one message. With the lengths below they stay under
/// the 6000 characters Discord takes in all embeds of a message.
const ENTRIES: usize = 6;
const LONGEST_NAME: usize = 200;
const LONGEST_VALUE: usize = 700;

/// One embed for each entry, with how often it came if that was more than once.
fn embeds(batch: &[(Entry, usize)], at: jiff::Timestamp) -> serde_json::Value {
    let all: Vec<_> = batch
        .iter()
        .map(|(entry, times)| {
            let (sign, colour) = match entry.level {
                Level::ERROR => ("🔴", 0xED_42_45),
                Level::WARN => ("🟡", 0xFE_E7_5C),
                _ => ("🔵", 0x58_65_F2),
            };
            let mut title = shorten(&format!("{sign} {}", entry.message), LONGEST_NAME);
            if *times > 1 {
                let _ = write!(title, " ×{times}");
            }
            let mut text = String::new();
            for (field, content) in &entry.fields {
                let content = shorten(&content.replace('`', "'"), 300);
                let _ = writeln!(text, "**{field}:** `{content}`");
            }
            serde_json::json!({
                "title": title,
                "description": shorten(text.trim_end(), LONGEST_VALUE),
                "color": colour,
                "footer": { "text": entry.target.trim_start_matches("himeko_bot::") },
                "timestamp": at.to_string(),
            })
        })
        .collect();
    serde_json::json!({ "embeds": all, "allowed_mentions": { "parse": [] } })
}

/// Takes out the secrets of the configuration, and queries of addresses, which
/// may be signed.
fn redact(text: &str, config: &Config) -> String {
    let mut text = text.to_owned();
    for secret in config.secrets() {
        text = text.replace(secret, "(secret)");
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
        let mut batch: Vec<(Entry, usize)> = Vec::new();
        let mut count = 0;
        let mut waiting = Vec::new();
        let mut next = Some(first);
        // What comes together is sent together.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            match next.take() {
                Some(Message::Entry(entry)) => {
                    count += 1;
                    match batch.iter_mut().find(|(known, _)| *known == entry) {
                        Some((_, times)) => *times += 1,
                        None => batch.push((entry, 1)),
                    }
                }
                Some(Message::Flush(done)) => {
                    waiting.push(done);
                    break;
                }
                None => break,
            }
            if batch.len() == ENTRIES {
                break;
            }
            next = tokio::time::timeout_at(deadline, lines.recv())
                .await
                .ok()
                .flatten();
        }
        if count > 0 {
            let sent = send(&web, &config, &embeds(&batch, jiff::Timestamp::now())).await;
            if sent { &SENT } else { &DROPPED }.fetch_add(count, Relaxed);
        }
        for done in waiting {
            let _ = done.send(());
        }
    }
}

async fn send(web: &reqwest::Client, config: &Snapshot<Config>, body: &serde_json::Value) -> bool {
    for attempt in 0..4_u32 {
        // Read every time: a reload may have replaced it.
        let address = config.get().logging.webhook_url.clone();
        if address.is_empty() {
            return false;
        }
        let wait = match web.post(address.expose()).json(body).send().await {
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
    fn modules_have_their_own_levels() {
        let logging = |modules: &str| {
            let file = format!(
                "bot: {{token: a.b.c, owner_id: 1}}\nlogging: {{webhook_modules: {{{modules}}}}}\n"
            );
            Config::parse(&file).map(|config| config.logging)
        };
        let usual = logging("").unwrap();
        assert!(passes("himeko_bot::speech::rooms", Level::WARN, &usual));
        assert!(!passes("himeko_bot::speech::rooms", Level::INFO, &usual));
        assert!(passes(EVENTS, Level::INFO, &usual), "in any case");
        assert!(passes("himeko_store", Level::ERROR, &usual));

        let chosen = logging("speech: off, bulletin: error, gateway: info, events: off").unwrap();
        assert!(!passes("himeko_bot::speech::rooms", Level::ERROR, &chosen));
        assert!(!passes("himeko_bot::bulletin", Level::WARN, &chosen));
        assert!(passes("himeko_bot::bulletin", Level::ERROR, &chosen));
        assert!(passes("himeko_bot::gateway", Level::INFO, &chosen));
        assert!(!passes(EVENTS, Level::INFO, &chosen));

        assert!(logging("speach: off").is_err(), "a misspelt module");
    }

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

    fn entry(level: Level, message: &str, fields: &[(&'static str, &str)]) -> Entry {
        Entry {
            level,
            target: "himeko_bot::intelligence::router",
            message: message.into(),
            fields: fields.iter().map(|(n, v)| (*n, (*v).into())).collect(),
        }
    }

    #[test]
    fn every_entry_is_an_embed_and_discord_takes_them_all() {
        let fields = [("provider", "vireonix"), ("error", "answered `502`")];
        let warning = entry(Level::WARN, "no answer", &fields);
        let error = entry(Level::ERROR, "stopped", &[]);
        let body = embeds(&[(warning, 2), (error, 1)], jiff::Timestamp::UNIX_EPOCH);
        assert!(body.get("content").is_none());
        let (first, second) = (&body["embeds"][0], &body["embeds"][1]);
        assert_eq!(first["title"], "🟡 no answer ×2");
        assert_eq!(first["color"], 0xFE_E7_5C);
        assert_eq!(first["timestamp"], "1970-01-01T00:00:00Z");
        assert_eq!(first["footer"]["text"], "intelligence::router");
        assert_eq!(
            first["description"],
            "**provider:** `vireonix`\n**error:** `answered '502'`"
        );
        assert_eq!(second["title"], "🔴 stopped");
        assert_eq!(second["color"], 0xED_42_45);

        let long = "x".repeat(5000);
        let all = [("a", long.as_str()), ("b", &long), ("c", &long)];
        let batch = vec![(entry(Level::WARN, &long, &all), 1000); ENTRIES];
        let body = embeds(&batch, jiff::Timestamp::UNIX_EPOCH);
        let mut total = 0;
        for embed in body["embeds"].as_array().unwrap() {
            let length = |part: &serde_json::Value| part.as_str().unwrap().chars().count();
            assert!(length(&embed["title"]) <= 256);
            total += length(&embed["title"])
                + length(&embed["description"])
                + length(&embed["footer"]["text"]);
        }
        assert!(total < 5900, "{total}");
    }

    /// Needs `HIMEKO_LIVE_CONFIG`, and writes to the webhook in that file.
    #[tokio::test]
    #[ignore = "writes to Discord"]
    async fn live_webhook() {
        crate::ensure_crypto_provider();
        let path = std::env::var("HIMEKO_LIVE_CONFIG").unwrap();
        let config = Snapshot::new(Config::load(path.as_ref()).unwrap());
        let fields = [
            ("provider", "example"),
            ("error", "the service answered 502"),
        ];
        let batch = [
            (
                entry(Level::WARN, "no answer (test of the log channel)", &fields),
                2,
            ),
            (entry(Level::INFO, "nothing is wrong", &[]), 1),
        ];
        let body = embeds(&batch, jiff::Timestamp::now());
        assert!(send(&reqwest::Client::new(), &config, &body).await);
    }

    #[test]
    fn levels_are_compared_the_right_way() {
        let passes = |level, webhook_level| {
            let wanted = Logging {
                webhook_level,
                ..Logging::default()
            };
            passes("himeko_bot::speech", level, &wanted)
        };
        assert!(passes(Level::ERROR, Severity::Warn) && passes(Level::WARN, Severity::Warn));
        assert!(!passes(Level::INFO, Severity::Warn) && passes(Level::INFO, Severity::Info));
    }
}
