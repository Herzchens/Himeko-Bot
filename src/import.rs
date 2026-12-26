//! Taking over the configuration of V1.
//!
//! Secrets and engine settings go into a new configuration file, and what
//! people built up over time goes into the database. V1's files are only read.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use himeko_core::policy::{Effect, Feature, Rule, Scope, Subject, Target};
use himeko_core::settings::Gender;
use himeko_core::text::dictionary::{Conflict, Dictionary, normal_key};
use himeko_store::Store;
use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

use crate::config::{self, Config, Provider, Secret, parse_error};

/// The settings that V2 still knows. Everything else is reported.
#[derive(Deserialize)]
struct Old {
    bot: OldBot,
    permissions: OldPermissions,
    tts: OldSpeech,
    #[serde(default)]
    abbreviations: Pairs,
    #[serde(default)]
    ai: OldAi,
    #[serde(default)]
    logging: OldLogging,
    #[serde(default)]
    rank: Option<IgnoredAny>,
    #[serde(default)]
    voice_status: Option<IgnoredAny>,
    #[serde(default)]
    console_chat: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct OldBot {
    token: Secret,
}

#[derive(Deserialize)]
struct OldPermissions {
    owner_id: u64,
    /// Without a value in some old files.
    #[serde(default)]
    allowed_users: Option<Vec<u64>>,
}

#[derive(Deserialize)]
struct OldSpeech {
    provider: String,
    #[serde(default)]
    msedge: Vec<BTreeMap<String, String>>,
    #[serde(default)]
    default_gender: Option<String>,
    #[serde(default)]
    rate: i32,
    #[serde(default)]
    pitch: i32,
    #[serde(default)]
    max_chars: u32,
}

#[derive(Default, Deserialize)]
struct OldAi {
    #[serde(default)]
    custom_answers: Pairs,
}

#[derive(Default, Deserialize)]
struct OldLogging {
    #[serde(default)]
    webhook_url: Secret,
}

/// A map in the order of the file, with repeated keys.
#[derive(Default)]
struct Pairs(Vec<(String, String)>);

impl<'de> Deserialize<'de> for Pairs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Pairs;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of texts")
            }

            fn visit_unit<E>(self) -> Result<Pairs, E> {
                Ok(Pairs::default())
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pairs, A::Error> {
                let mut pairs = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    pairs.push(pair);
                }
                Ok(Pairs(pairs))
            }
        }
        deserializer.deserialize_any(Reader)
    }
}

/// What was read, ready to be written.
pub struct Plan {
    pub config: String,
    pub words: Vec<(String, String)>,
    pub conflicts: Vec<Conflict>,
    pub users: Vec<u64>,
    pub report: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Config(#[from] config::Error),
    #[error("{0}")]
    Store(#[from] himeko_store::Error),
    #[error("cannot write the new configuration: {0}")]
    Write(std::io::Error),
    #[error("this file was imported before; nothing was changed")]
    Again,
}

/// What an allowed user of V1 could use, and no more.
const GRANTED: [Feature; 3] = [Feature::Speech, Feature::Intelligence, Feature::Assistance];

pub fn plan(text: &str) -> Result<Plan, Error> {
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::PassThrough,
    };
    let old: Old =
        serde_saphyr::from_str_with_options(text, options).map_err(|error| parse_error(&error))?;

    let mut report = String::new();
    let found = old.abbreviations.0.len();
    let (_, conflicts) = Dictionary::new(old.abbreviations.0.clone());
    // The later entry wins, as it did in V1.
    let mut words = BTreeMap::new();
    for (written, spoken) in old.abbreviations.0 {
        words.insert(normal_key(&written), (written, spoken));
    }
    let _ = writeln!(report, "Dictionary: {found} entries, {} words", words.len());
    for conflict in &conflicts {
        let _ = writeln!(
            report,
            "  conflict on {:?}: {:?} is kept, {:?} is dropped",
            conflict.key, conflict.kept, conflict.dropped
        );
    }

    let owner = old.permissions.owner_id;
    let mut users = old.permissions.allowed_users.unwrap_or_default();
    let listed = users.len();
    users.retain(|user| *user != 0 && *user != owner);
    users.sort_unstable();
    users.dedup();
    let _ = writeln!(
        report,
        "Allowed users: {listed} listed, {} rules (owner and repeats excluded)",
        users.len()
    );

    let speech = &old.tts;
    let provider = if speech.provider == "msedge" {
        Provider::Edge
    } else {
        Provider::Gtts
    };
    if !matches!(speech.provider.as_str(), "msedge" | "gtts") {
        let _ = writeln!(
            report,
            "Speech provider {:?} is retired: gTTS takes its place",
            speech.provider
        );
    }
    if speech.max_chars != 0 {
        let _ = writeln!(
            report,
            "tts.max_chars is now set by each server: {}",
            speech.max_chars
        );
    }
    let voice = |name: &str| speech.msedge.iter().find_map(|map| map.get(name));
    let gender = match speech.default_gender.as_deref() {
        Some("male") => Gender::Male,
        _ => Gender::Female,
    };
    for (name, there) in [
        ("rank", old.rank.is_some()),
        ("voice_status", old.voice_status.is_some()),
        ("console_chat", old.console_chat.is_some()),
    ] {
        if there {
            let _ = writeln!(report, "Retired and not taken over: {name}");
        }
    }
    let _ = writeln!(
        report,
        "Retired and not taken over: the Gemini and Groq keys (see intelligence.providers in config.example.yml)"
    );

    // JSON strings are YAML strings, so quoting is left to serde_json.
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let mut config = String::from("# Written by `himeko-bot import-v1`. Keep it private.\n\n");
    let _ = write!(
        config,
        "bot:\n  token: {}\n  owner_id: {owner}\n\nspeech:\n  provider: {}\n  default_gender: {}\n  rate: {}\n  pitch: {}\n",
        quoted(old.bot.token.expose()),
        if provider == Provider::Edge {
            "edge"
        } else {
            "gtts"
        },
        if gender == Gender::Male {
            "male"
        } else {
            "female"
        },
        speech.rate,
        speech.pitch,
    );
    let voices = [("vi", "female", "male"), ("en", "en_female", "en_male")];
    let voices: Vec<_> = voices
        .into_iter()
        .filter_map(|(language, female, male)| Some((language, voice(female)?, voice(male)?)))
        .collect();
    if !voices.is_empty() {
        config.push_str("  voices:\n");
        for (language, female, male) in voices {
            let _ = writeln!(
                config,
                "    {language}: {{female: {}, male: {}}}",
                quoted(female),
                quoted(male)
            );
        }
    }
    let answers = old.ai.custom_answers.0;
    let _ = writeln!(report, "Fixed answers: {}", answers.len());
    if !answers.is_empty() {
        config.push_str("\nintelligence:\n  answers:\n");
        for (question, answer) in answers.into_iter().collect::<BTreeMap<_, _>>() {
            let _ = writeln!(config, "    {}: {}", quoted(&question), quoted(&answer));
        }
    }
    let webhook = old.logging.webhook_url;
    let _ = writeln!(
        report,
        "Logging webhook: {}",
        if webhook.is_empty() {
            "none"
        } else {
            "taken over"
        }
    );
    if !webhook.is_empty() {
        let _ = write!(
            config,
            "\nlogging:\n  webhook_url: {}\n",
            quoted(webhook.expose())
        );
    }
    // What was written has to be readable by the bot.
    Config::parse(&config)?;
    Ok(Plan {
        config,
        words: words.into_values().collect(),
        conflicts,
        users,
        report,
    })
}

/// Writes the plan. The configuration file must not exist yet.
pub async fn apply(plan: &Plan, target: &Path, store: &Store, now: i64) -> Result<(), Error> {
    if target.exists() {
        let exists =
            std::io::Error::new(std::io::ErrorKind::AlreadyExists, "the file exists already");
        return Err(Error::Write(exists));
    }
    let rules = plan.users.iter().flat_map(|user| {
        GRANTED.map(|feature| Rule {
            scope: Scope::Bot,
            subject: Subject::User(*user),
            target: Target::Feature(feature),
            effect: Effect::Allow,
        })
    });
    write_private(target, &plan.config).map_err(Error::Write)?;
    let result = match store
        .import("v1", plan.words.clone(), rules.collect(), now)
        .await
    {
        Ok(true) => return Ok(()),
        Ok(false) => Error::Again,
        Err(error) => error.into(),
    };
    // The file of a failed attempt would only be in the way of the next.
    std::fs::remove_file(target).map_err(Error::Write)?;
    Err(result)
}

/// Readable by the owner of the process only.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use himeko_core::policy::{Actor, Level, Policy, Request};

    use super::*;

    const OLD: &str = r#"
bot:
  token: "aaa.bbb.ccc"
  application_id: 7
permissions:
  owner_id: 1
  allowed_users: [2, 3, 3, 1]
tts:
  provider: "gtts"
  default_gender: "male"
  rate: 0
  pitch: 0
  max_chars: 0
  audio_format: "audio-24khz-48kbitrate-mono-mp3"
  msedge:
    - female: "vi-VN-HoaiMyNeural"
    - male: "vi-VN-NamMinhNeural"
    - en_female: "en-US-JennyNeural"
    - en_male: "en-US-GuyNeural"
  vieneu:
    - server_url: "http://127.0.0.1:7799"
abbreviations:
  ko: "không"
  đm: "địt mẹ"
  "<(\")": "chim cánh cụt"
  ko: "không"
  đm: "đệ mờ"
ai:
  enabled: true
  api_key: "sk-old-gemini"
  custom_answers:
    "Ai tạo ra bạn?": "Herzchen!"
rank:
  enabled: true
  ranks: ["CHÓ"]
logging:
  webhook_url: "https://discord.com/api/webhooks/1/hush"
  control_channel_id: 0
"#;

    #[test]
    fn everything_still_used_is_taken_over_and_the_rest_is_named() {
        let plan = plan(OLD).unwrap();
        let config = Config::parse(&plan.config).unwrap();
        assert_eq!(
            (config.bot.owner_id, config.bot.token.expose()),
            (1, "aaa.bbb.ccc")
        );
        assert_eq!(config.speech.default_gender, Gender::Male);
        assert_eq!(config.intelligence.answers["Ai tạo ra bạn?"], "Herzchen!");
        assert!(config.logging.webhook_url.expose().ends_with("hush"));
        assert_eq!(plan.users, [2, 3]);
        assert_eq!(plan.words.len(), 3);
        assert!(plan.words.contains(&("đm".into(), "đệ mờ".into())));
        assert_eq!(plan.conflicts.len(), 1);
        for part in ["5 entries, 3 words", "\"đm\"", "rank"] {
            assert!(plan.report.contains(part), "{}", plan.report);
        }
        for secret in ["aaa", "hush", "sk-old"] {
            assert!(!plan.report.contains(secret));
        }
        assert!(!plan.config.contains("sk-old"));
    }

    #[tokio::test]
    async fn access_is_not_widened_and_importing_twice_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_memory().await.unwrap();
        let plan = plan(OLD).unwrap();
        apply(&plan, &folder.path().join("config.yml"), &store, 5)
            .await
            .unwrap();
        let policy = Policy::new(
            1,
            store.rules().await.unwrap(),
            store.modes().await.unwrap(),
        );
        let may = |user, feature| {
            let request = Request {
                feature,
                command: "x",
                level: Level::Everyone,
            };
            policy
                .check(
                    &Actor {
                        user,
                        server: Some(9),
                        ..Actor::default()
                    },
                    &request,
                )
                .is_allowed()
        };
        assert!(
            may(2, Feature::Speech) && may(3, Feature::Intelligence) && may(1, Feature::Speech)
        );
        assert!(!may(4, Feature::Speech) && !may(4, Feature::Intelligence));
        assert_eq!(store.words().await.unwrap().len(), 3);

        let other = folder.path().join("other.yml");
        assert!(matches!(
            apply(&plan, &other, &store, 6).await,
            Err(Error::Again)
        ));
        assert!(!other.exists());
        let existing = apply(
            &plan,
            &folder.path().join("config.yml"),
            &Store::in_memory().await.unwrap(),
            6,
        )
        .await;
        assert!(matches!(existing, Err(Error::Write(_))));
    }
}
