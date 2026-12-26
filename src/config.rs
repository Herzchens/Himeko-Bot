//! The configuration file: what the operator decides before the bot starts,
//! secrets included. Everything that changes while it runs is in the database.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use himeko_core::settings::Gender;
use himeko_core::text::language::Language;
use serde::{Deserialize, Serialize};

/// A value that is never printed.
#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "(empty)"
        } else {
            "(secret)"
        })
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bot: Bot,
    #[serde(default)]
    pub storage: Storage,
    #[serde(default)]
    pub speech: Speech,
    #[serde(default)]
    pub intelligence: Intelligence,
    #[serde(default)]
    pub bulletin: Bulletin,
    #[serde(default)]
    pub logging: Logging,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bot {
    pub token: Secret,
    pub owner_id: u64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    pub database: PathBuf,
    pub backups: PathBuf,
    pub keep: usize,
    pub every_hours: u32,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            database: "himeko.db".into(),
            backups: "backups".into(),
            keep: 7,
            every_hours: 24,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Gtts,
    Edge,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Voices {
    pub female: String,
    pub male: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Speech {
    pub provider: Provider,
    pub default_gender: Gender,
    /// Edge only: percent and hertz around the voice's own.
    pub rate: i32,
    pub pitch: i32,
    /// Edge voices by language: vi, en, zh, ja, ko.
    pub voices: BTreeMap<String, Voices>,
    /// Clean days after a penalty that wipe its history.
    pub clean_days: u32,
}

impl Default for Speech {
    fn default() -> Self {
        let voices = [
            ("vi", "vi-VN-HoaiMyNeural", "vi-VN-NamMinhNeural"),
            ("en", "en-US-JennyNeural", "en-US-GuyNeural"),
            ("zh", "zh-CN-XiaoxiaoNeural", "zh-CN-YunxiNeural"),
            ("ja", "ja-JP-NanamiNeural", "ja-JP-KeitaNeural"),
            ("ko", "ko-KR-SunHiNeural", "ko-KR-InJoonNeural"),
        ];
        Self {
            provider: Provider::default(),
            default_gender: Gender::default(),
            rate: 0,
            pitch: 0,
            voices: voices
                .map(|(language, female, male)| {
                    (
                        language.to_owned(),
                        Voices {
                            female: female.to_owned(),
                            male: male.to_owned(),
                        },
                    )
                })
                .into(),
            clean_days: 7,
        }
    }
}

impl Speech {
    /// The configured voice, or the built-in one for a language left out.
    pub fn voice(&self, language: Language, gender: Gender) -> String {
        let code = language.code();
        let defaults = Self::default();
        let voices = self.voices.get(code).or_else(|| defaults.voices.get(code));
        voices.map_or_else(String::new, |voices| match gender {
            Gender::Female => voices.female.clone(),
            Gender::Male => voices.male.clone(),
        })
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Intelligence {
    pub enabled: bool,
    /// Cloudflare Workers AI, on a Workers Free account.
    pub account_id: String,
    pub api_token: Secret,
    /// Name of an AI Gateway to send the requests through.
    pub gateway: Option<String>,
    pub model: String,
    pub fallback_model: Option<String>,
    /// Requests a day, for one person and for everybody.
    pub daily_per_user: u32,
    pub daily_total: u32,
    /// Part of the daily total that only direct questions may use, in percent.
    pub reserve_percent: u8,
    /// Functions, groups or features the model never gets, whoever asks.
    pub deny: BTreeSet<String>,
    /// If this is not empty, the model gets nothing else.
    pub allow: BTreeSet<String>,
    /// Fixed answers to fixed questions, given without a model.
    pub answers: BTreeMap<String, String>,
}

impl Default for Intelligence {
    fn default() -> Self {
        Self {
            enabled: false,
            account_id: String::new(),
            api_token: Secret::default(),
            gateway: None,
            model: "@cf/google/gemma-4-26b-a4b-it".into(),
            fallback_model: Some("@cf/zai-org/glm-4.7-flash".into()),
            daily_per_user: 40,
            daily_total: 300,
            reserve_percent: 50,
            deny: BTreeSet::new(),
            allow: BTreeSet::new(),
            answers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Bulletin {
    pub enabled: bool,
    /// Names of sources that are not asked.
    pub without: Vec<String>,
}

impl Default for Bulletin {
    fn default() -> Self {
        Self {
            enabled: true,
            without: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    #[default]
    Warn,
    Error,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Logging {
    /// A Discord webhook in a private channel. Empty switches it off.
    pub webhook_url: Secret,
    pub webhook_level: Severity,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read the file: {0}")]
    Read(#[from] std::io::Error),
    /// Only the place is given: the parser quotes the source, secrets included.
    #[error("invalid YAML, or an unknown, missing or repeated setting{0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(&'static str),
}

/// The parser's message without the text it quotes.
pub(crate) fn parse_error(error: &serde_saphyr::Error) -> Error {
    let place = error
        .location()
        .map(|at| format!(" near line {}", at.line()));
    Error::Parse(place.unwrap_or_default())
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, Error> {
        Self::parse(&std::fs::read_to_string(path)?)
    }

    pub fn parse(text: &str) -> Result<Self, Error> {
        let config: Self = serde_saphyr::from_str(text).map_err(|error| parse_error(&error))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), Error> {
        let token = self.bot.token.expose();
        let rule = |fine: bool, why: &'static str| {
            if fine {
                Ok(())
            } else {
                Err(Error::Invalid(why))
            }
        };
        rule(
            token.split('.').count() == 3 && !token.contains(char::is_whitespace),
            "bot.token is not a Discord bot token",
        )?;
        rule(self.bot.owner_id != 0, "bot.owner_id is missing")?;
        rule(
            (1..=365).contains(&self.storage.keep),
            "storage.keep has to be between 1 and 365",
        )?;
        rule(
            (1..=720).contains(&self.storage.every_hours),
            "storage.every_hours has to be between 1 and 720",
        )?;
        rule(
            (-50..=100).contains(&self.speech.rate),
            "speech.rate has to be between -50 and 100",
        )?;
        rule(
            (-50..=50).contains(&self.speech.pitch),
            "speech.pitch has to be between -50 and 50",
        )?;
        rule(
            (1..=365).contains(&self.speech.clean_days),
            "speech.clean_days has to be between 1 and 365",
        )?;
        rule(
            self.speech
                .voices
                .keys()
                .all(|code| Language::from_code(code).is_some()),
            "speech.voices knows vi, en, zh, ja and ko",
        )?;
        let ai = &self.intelligence;
        rule(
            ai.reserve_percent <= 100,
            "intelligence.reserve_percent is above 100",
        )?;
        if ai.enabled {
            let id = &ai.account_id;
            rule(
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "intelligence.account_id is not a Cloudflare account ID",
            )?;
            rule(
                !ai.api_token.is_empty(),
                "intelligence.api_token is missing",
            )?;
            rule(
                ai.model.starts_with("@cf/"),
                "intelligence.model has to be a Workers AI model",
            )?;
        }
        let webhook = self.logging.webhook_url.expose();
        rule(
            webhook.is_empty()
                || [
                    "https://discord.com/api/",
                    "https://canary.discord.com/api/",
                    "https://discordapp.com/api/",
                ]
                .iter()
                .any(|start| webhook.starts_with(start)),
            "logging.webhook_url is not a Discord webhook",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = "bot:\n  token: aaa.bbb.ccc\n  owner_id: 42\n";

    #[test]
    fn a_short_file_is_enough_and_its_token_is_never_shown() {
        let config = Config::parse(VALID).unwrap();
        assert_eq!((config.bot.owner_id, config.storage.keep), (42, 7));
        assert_eq!(
            config.speech.voice(Language::Vietnamese, Gender::Male),
            "vi-VN-NamMinhNeural"
        );
        assert!(!format!("{config:?}").contains("aaa"));
    }

    #[test]
    fn the_example_needs_only_a_token_and_an_owner() {
        let example = include_str!("../config.example.yml");
        assert!(matches!(Config::parse(example), Err(Error::Invalid(_))));
        let filled = example
            .replace("YOUR_DISCORD_BOT_TOKEN", "a.b.c")
            .replace("owner_id: 0", "owner_id: 1");
        let mut config = Config::parse(&filled).unwrap();
        assert_eq!(config.speech, Speech::default());
        config.bot = Config::parse(VALID).unwrap().bot;
        assert_eq!(config, Config::parse(VALID).unwrap());
    }

    #[test]
    fn errors_name_the_place_but_not_the_content() {
        for text in [
            "bot:\n  token: hunter2.secret.x\n  owner_id: 1\n  tokne: hunter2\n",
            "bot:\n  token: hunter2\n  owner_id: 1\n",
            "bot: [hunter2",
            "bot:\n  token: a.b.c\n  owner_id: hunter2\n",
        ] {
            let error = Config::parse(text).unwrap_err();
            assert!(
                !format!("{error} {error:?}").contains("hunter2"),
                "{error:?}"
            );
        }
    }

    #[test]
    fn wrong_values_are_refused() {
        let with = |more: &str| Config::parse(&format!("{VALID}{more}"));
        assert!(Config::parse(&VALID.replace("42", "0")).is_err());
        assert!(with("logging:\n  webhook_url: https://example.com/api/webhooks/1/x\n").is_err());
        assert!(with("intelligence:\n  enabled: true\n").is_err());
        assert!(with("speech:\n  voices:\n    fr: {female: a, male: b}\n").is_err());
        assert!(with("speech:\n  provider: vieneu\n").is_err());
        assert!(with("speech:\n  provider: edge\n  rate: 20\n").is_ok());
    }
}
