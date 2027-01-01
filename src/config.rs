//! The configuration file: what the operator decides before the bot starts,
//! secrets included. Everything that changes while it runs is in the database.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use himeko_core::settings::{Gender, Persona};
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
    /// Tokens of further bots that only read aloud, each in another voice
    /// channel. An empty one keeps the numbers of those behind it.
    #[serde(default)]
    pub instances: Vec<Secret>,
}

impl Bot {
    /// Number and token of the further bots. Number 0 is the main one.
    pub fn helpers(&self) -> impl Iterator<Item = (u8, &Secret)> {
        (1_u8..)
            .zip(&self.instances)
            .filter(|(_, token)| !token.is_empty())
    }
}

/// Bots besides the main one.
pub const MOST_INSTANCES: usize = 9;

/// The part of a token that says whose it is.
fn account(token: &Secret) -> &str {
    token.expose().split('.').next().unwrap_or_default()
}

fn is_token(token: &Secret) -> bool {
    let token = token.expose();
    token.split('.').count() == 3 && !token.contains(char::is_whitespace)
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
    /// Services that may answer, by a name of the operator's choice.
    pub providers: BTreeMap<String, AiProvider>,
    /// Services that search the web, in the order in which they are asked.
    pub search: Vec<SearchProvider>,
    /// Requests a day, for one person and for everybody. 0 means no limit.
    pub daily_per_user: u32,
    pub daily_total: u32,
    /// Part of the daily total that only direct questions may use, in percent.
    pub reserve_percent: u8,
    /// Days for which questions and answers stay in the database, to improve
    /// how they are answered. Nothing is kept if this is 0.
    pub keep_conversations_days: u16,
    /// How she talks where she chats like a member. Empty means the built-in way.
    pub chat_style: String,
    /// Whether adults may ask her to play their partner for a day.
    pub roleplay: bool,
    /// A directory with files such as `cold.md` that replace the built-in words
    /// of a persona. Empty means none.
    pub personas: PathBuf,
    /// What these files say, by persona.
    #[serde(skip)]
    pub persona_texts: BTreeMap<String, String>,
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
            providers: BTreeMap::new(),
            search: Vec::new(),
            daily_per_user: 40,
            daily_total: 300,
            reserve_percent: 50,
            keep_conversations_days: 0,
            chat_style: String::new(),
            roleplay: false,
            personas: PathBuf::new(),
            persona_texts: BTreeMap::new(),
            deny: BTreeSet::new(),
            allow: BTreeSet::new(),
            answers: BTreeMap::new(),
        }
    }
}

impl Intelligence {
    /// Whether one person has had all their requests of the day.
    pub const fn is_used_up(&self, used: u32) -> bool {
        self.daily_per_user != 0 && used >= self.daily_per_user
    }

    /// The same for everybody together. What nobody asked for has to leave the
    /// reserve alone.
    pub fn is_spent(&self, used: u32, unasked: bool) -> bool {
        let reserve = if unasked {
            self.reserve_percent.min(100)
        } else {
            0
        };
        let most = u64::from(self.daily_total) * u64::from(100 - reserve) / 100;
        self.daily_total != 0 && u64::from(used) >= most
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    Tavily,
    Exa,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SearchProvider {
    pub kind: SearchKind,
    pub api_key: Secret,
    /// Searches a day, counted since the bot started. 0 means no limit.
    #[serde(default = "free_searches")]
    pub daily_requests: u32,
}

/// About what a thousand a month allow.
const fn free_searches() -> u32 {
    30
}

/// Kinds of information in a request to a model.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Data {
    /// What the person asks and asked Himeko to remember, with the names of
    /// the person, server and channel.
    Question,
    /// What the bot's own functions returned.
    Functions,
    /// What other people wrote.
    Others,
    /// Documents and instructions of the server.
    Knowledge,
    /// Conversations that only one person sees.
    Direct,
    /// Not information but an occasion: she speaks up unasked. It needs many
    /// requests, so a small allowance can be kept for questions.
    Chatter,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Cloudflare Workers AI, on a Workers Free account.
    Cloudflare,
    Kado,
    /// Anything else with the chat completions interface of OpenAI.
    Compatible,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AiProvider {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub kind: ProviderKind,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: Secret,
    #[serde(default)]
    pub account_id: String,
    /// Name of a Cloudflare AI Gateway to send the requests through.
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub models: Vec<ServedModel>,
    /// What may be sent there. Nothing else ever is.
    #[serde(default)]
    pub data: BTreeSet<Data>,
    /// Requests a day, counted since the bot started.
    #[serde(default)]
    pub daily_requests: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServedModel {
    pub id: String,
    /// The operator's judgement, from 0 to 100.
    #[serde(default = "average")]
    pub quality: u8,
    #[serde(default)]
    pub pictures: bool,
    #[serde(default = "yes")]
    pub functions: bool,
}

const fn yes() -> bool {
    true
}

const fn average() -> u8 {
    50
}

impl AiProvider {
    /// Requests that do not say what they contain go nowhere.
    pub fn may_get(&self, data: &BTreeSet<Data>) -> bool {
        !data.is_empty() && data.is_subset(&self.data)
    }

    /// The configured models, or those known to work.
    pub fn models(&self) -> Vec<ServedModel> {
        let model = |id: &str, quality, pictures| ServedModel {
            id: id.into(),
            quality,
            pictures,
            functions: true,
        };
        match self.kind {
            _ if !self.models.is_empty() => self.models.clone(),
            ProviderKind::Cloudflare => vec![
                model("@cf/google/gemma-4-26b-a4b-it", 60, true),
                model("@cf/zai-org/glm-4.7-flash", 20, false),
            ],
            ProviderKind::Kado => vec![model("kado", 50, true)],
            ProviderKind::Compatible => Vec::new(),
        }
    }

    fn problem(&self) -> Option<&'static str> {
        let id = &self.account_id;
        let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"]
            .iter()
            .filter_map(|start| self.base_url.strip_prefix(start))
            .any(|rest| rest.is_empty() || rest.starts_with([':', '/']));
        let url = local || self.base_url.starts_with("https://");
        match self.kind {
            _ if self.data.is_empty() => {
                Some("an AI provider needs data: the kinds of information it may get")
            }
            _ if self
                .models
                .iter()
                .any(|model| model.id.is_empty() || model.quality > 100) =>
            {
                Some("a model of an AI provider has no id or a quality above 100")
            }
            ProviderKind::Cloudflare
                if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Some("account_id of an AI provider is not a Cloudflare account ID")
            }
            ProviderKind::Cloudflare
                if self
                    .models
                    .iter()
                    .any(|model| !model.id.starts_with("@cf/")) =>
            {
                Some("Cloudflare only gets Workers AI models, which start with @cf/")
            }
            ProviderKind::Cloudflare | ProviderKind::Kado if self.api_key.is_empty() => {
                Some("api_key of an AI provider is missing")
            }
            ProviderKind::Cloudflare | ProviderKind::Kado if !self.base_url.is_empty() => {
                Some("only compatible AI providers have a base_url")
            }
            ProviderKind::Compatible if !url => {
                Some("base_url of an AI provider has to use https, or this computer")
            }
            ProviderKind::Compatible if self.models.is_empty() => {
                Some("a compatible AI provider needs models")
            }
            _ => None,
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
    /// Other levels for single modules, such as `speech` or `bulletin`.
    pub webhook_modules: BTreeMap<String, ModuleLevel>,
    /// A private channel that shows what people and Himeko say to each other.
    pub conversation: Option<ConversationLog>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConversationLog {
    pub server_id: u64,
    pub channel_id: u64,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModuleLevel {
    Off,
    Info,
    Warn,
    Error,
}

/// The first part of what a log entry comes from. `events` are starts, stops,
/// reloads and changes of who may do what.
pub const MODULES: &[&str] = &[
    "app",
    "boards",
    "bulletin",
    "commands",
    "events",
    "gateway",
    "intelligence",
    "registry",
    "reload",
    "speech",
];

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

/// Longest text of a persona. It goes along with every question.
const LONGEST_PERSONA: usize = 4000;

/// Reads the operator's personas. Whoever names a directory wants to know if it
/// cannot be used.
fn persona_texts(directory: &Path) -> Result<BTreeMap<String, String>, Error> {
    let mut texts = BTreeMap::new();
    if directory.as_os_str().is_empty() {
        return Ok(texts);
    }
    if !directory.is_dir() {
        return Err(Error::Invalid("intelligence.personas is not a directory"));
    }
    for persona in Persona::ALL {
        let text = match std::fs::read_to_string(directory.join(format!("{}.md", persona.id()))) {
            Ok(text) => text.trim().replace("\r\n", "\n"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if text.is_empty() || text.chars().count() > LONGEST_PERSONA {
            return Err(Error::Invalid(
                "a file in intelligence.personas is empty or longer than 4000 characters",
            ));
        }
        texts.insert(persona.id().to_owned(), text);
    }
    Ok(texts)
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, Error> {
        let mut config = Self::parse(&std::fs::read_to_string(path)?)?;
        config.intelligence.persona_texts = persona_texts(&config.intelligence.personas)?;
        Ok(config)
    }

    pub fn parse(text: &str) -> Result<Self, Error> {
        let config: Self = serde_saphyr::from_str(text).map_err(|error| parse_error(&error))?;
        config.validate()?;
        Ok(config)
    }

    /// Everything that must never be shown or sent.
    pub fn secrets(&self) -> Vec<&str> {
        let mut secrets = vec![self.bot.token.expose(), self.logging.webhook_url.expose()];
        secrets.extend(self.bot.instances.iter().map(Secret::expose));
        for provider in self.intelligence.providers.values() {
            secrets.extend([provider.api_key.expose(), provider.account_id.as_str()]);
        }
        let search = &self.intelligence.search;
        secrets.extend(search.iter().map(|service| service.api_key.expose()));
        secrets.retain(|secret| !secret.is_empty());
        secrets
    }

    fn validate(&self) -> Result<(), Error> {
        let modules = &self.logging.webhook_modules;
        let rule = |fine: bool, why: &'static str| {
            if fine {
                Ok(())
            } else {
                Err(Error::Invalid(why))
            }
        };
        rule(
            is_token(&self.bot.token),
            "bot.token is not a Discord bot token",
        )?;
        rule(
            modules.keys().all(|name| MODULES.contains(&name.as_str())),
            "logging.webhook_modules names a module that does not exist",
        )?;
        rule(
            self.bot.instances.len() <= MOST_INSTANCES,
            "bot.instances has more than 9 tokens",
        )?;
        rule(
            self.bot.helpers().all(|(_, token)| is_token(token)),
            "bot.instances has something that is not a Discord bot token",
        )?;
        let mut accounts = BTreeSet::from([account(&self.bot.token)]);
        rule(
            self.bot
                .helpers()
                .all(|(_, token)| accounts.insert(account(token))),
            "bot.instances names the same bot twice; every instance needs its own",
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
        let mut working = ai.providers.values().filter(|provider| provider.enabled);
        if let Some(problem) = working.clone().find_map(AiProvider::problem) {
            return Err(Error::Invalid(problem));
        }
        rule(
            !ai.enabled || working.next().is_some(),
            "intelligence is enabled without a provider",
        )?;
        rule(
            self.logging
                .conversation
                .is_none_or(|log| log.server_id != 0 && log.channel_id != 0),
            "logging.conversation needs the IDs of a server and of a channel on it",
        )?;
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
    fn personas_come_from_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
        file("cold.md", "- Ít lời.\r\n- Xưng tôi.\r\n");
        file("notes.md", "not a persona");
        let texts = persona_texts(folder.path()).unwrap();
        assert_eq!(texts.len(), 1);
        assert_eq!(texts["cold"], "- Ít lời.\n- Xưng tôi.");
        file("lazy.md", &"dài".repeat(2000));
        assert!(persona_texts(folder.path()).is_err());
        assert!(persona_texts(&folder.path().join("nowhere")).is_err());
        assert!(persona_texts(Path::new("")).unwrap().is_empty());
    }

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
    fn the_providers_of_the_example_work_once_uncommented() {
        let example = include_str!("../config.example.yml");
        let from = example.find("  # providers:").unwrap();
        let block: String = example[from..]
            .lines()
            .take_while(|line| line.starts_with("  #"))
            .map(|line| format!("  {}\n", line.trim_start_matches("  # ")))
            .collect();
        let block = block
            .replace("YOUR_ACCOUNT_ID", &"a".repeat(32))
            .replace("YOUR_KEY", "k");
        let config =
            Config::parse(&format!("{VALID}intelligence:\n  enabled: true\n{block}")).unwrap();
        let providers = &config.intelligence.providers;
        assert_eq!(providers.len(), 6);
        assert!(providers.values().all(|provider| provider.enabled));
        assert!(!format!("{providers:?}").contains("\"k\""));
    }

    #[test]
    fn every_instance_is_another_bot() {
        let parse = |tokens: &str| {
            let file = format!("bot: {{token: a.b.c, owner_id: 1, instances: [{tokens}]}}\n");
            Config::parse(&file)
        };
        let config = parse("d.e.f, '', g.h.i").unwrap();
        let numbers: Vec<u8> = config.bot.helpers().map(|(number, _)| number).collect();
        assert_eq!(numbers, [1, 3]);
        assert!(config.secrets().contains(&"g.h.i"));
        assert!(!config.secrets().contains(&""));

        for wrong in ["nonsense", "a.x.y", "d.e.f, d.x.y"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
        let nine: Vec<String> = (0..9).map(|n| format!("n{n}.b.c")).collect();
        assert!(parse(&nine.join(", ")).is_ok());
        assert!(parse(&format!("{}, z.b.c", nine.join(", "))).is_err());
    }

    #[test]
    fn the_file_sets_the_limits_and_zero_lifts_them() {
        let limits = |text: &str| {
            let file = format!("bot: {{token: a.b.c, owner_id: 1}}\nintelligence: {{{text}}}\n");
            Config::parse(&file).unwrap().intelligence
        };
        let ai = limits("daily_per_user: 2, daily_total: 10, reserve_percent: 50");
        assert!(!ai.is_used_up(1) && ai.is_used_up(2));
        assert!(!ai.is_spent(4, true) && ai.is_spent(5, true));
        assert!(!ai.is_spent(9, false) && ai.is_spent(10, false));

        let none = limits("daily_per_user: 0, daily_total: 0");
        assert!(!none.is_used_up(u32::MAX));
        assert!(!none.is_spent(u32::MAX, true) && !none.is_spent(u32::MAX, false));

        // A small total whose share rounds to nothing is no missing limit.
        assert!(limits("daily_total: 1").is_spent(0, true));
        assert!(limits("daily_total: 5, reserve_percent: 100").is_spent(0, true));
        let huge = limits("daily_total: 4294967295, reserve_percent: 0");
        assert!(!huge.is_spent(u32::MAX - 1, true) && huge.is_spent(u32::MAX, true));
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
        assert!(with("logging:\n  conversation: {server_id: 1, channel_id: 2}\n").is_ok());
        for wrong in ["{server_id: 1}", "{server_id: 0, channel_id: 2}"] {
            assert!(with(&format!("logging:\n  conversation: {wrong}\n")).is_err());
        }
        assert!(with("intelligence:\n  enabled: true\n").is_err());
        let provider = |more: &str| {
            with(&format!(
                "intelligence:\n  enabled: true\n  providers:\n    a: {{{more}}}\n"
            ))
        };
        let fine = "kind: compatible, base_url: \"https://a.example/v1\", models: [{id: m}], data: [question]";
        assert!(provider(fine).is_ok());
        for (from, to) in [
            (", data: [question]", ""),
            (", models: [{id: m}]", ""),
            ("https://", "http://"),
            ("https://a.example", "http://localhost.evil.example"),
            ("kind: compatible", "kind: kado"),
            ("kind: compatible", "kind: cloudflare"),
        ] {
            assert!(provider(&fine.replace(from, to)).is_err(), "{to}");
        }
        assert!(provider(&fine.replace("https://a.example", "http://localhost:3001")).is_ok());
        assert!(with("speech:\n  voices:\n    fr: {female: a, male: b}\n").is_err());
        assert!(with("speech:\n  provider: vieneu\n").is_err());
        assert!(with("speech:\n  provider: edge\n  rate: 20\n").is_ok());
    }
}
