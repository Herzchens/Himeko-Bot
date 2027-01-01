//! What servers and people choose for themselves.
//!
//! Every field has a default, so that older documents stay readable.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::policy::Feature;

/// The languages Himeko answers in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    #[serde(rename = "vi")]
    Vi,
    #[serde(rename = "en")]
    En,
}

impl Locale {
    /// From a Discord locale such as `en-GB`. Others have no translation.
    pub fn from_code(code: &str) -> Option<Self> {
        match code.split('-').next()? {
            "vi" => Some(Self::Vi),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
        }
    }

    /// The person's own choice, then the server's, then what their Discord uses.
    pub fn choose(user: Option<Self>, server: Option<Self>, client: &str) -> Self {
        user.or(server)
            .or_else(|| Self::from_code(client))
            .unwrap_or(Self::En)
    }

    pub const fn pick<'a>(self, vi: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Vi => vi,
            Self::En => en,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gender {
    #[default]
    Female,
    Male,
}

/// How Himeko behaves toward one person. Never who she is or what she may do.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Persona {
    #[default]
    Default,
    AdultMale,
    AdultFemale,
    TeenMale,
    TeenFemale,
    OlderBrother,
    OlderSister,
    YoungerBrother,
    YoungerSister,
    Chaotic,
    Dominant,
    Aristocratic,
    Cold,
    Mischievous,
    Strict,
    Energetic,
    Lazy,
    Dramatic,
}

impl Persona {
    pub const ALL: [Self; 18] = [
        Self::Default,
        Self::AdultMale,
        Self::AdultFemale,
        Self::TeenMale,
        Self::TeenFemale,
        Self::OlderBrother,
        Self::OlderSister,
        Self::YoungerBrother,
        Self::YoungerSister,
        Self::Chaotic,
        Self::Dominant,
        Self::Aristocratic,
        Self::Cold,
        Self::Mischievous,
        Self::Strict,
        Self::Energetic,
        Self::Lazy,
        Self::Dramatic,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AdultMale => "adult-male",
            Self::AdultFemale => "adult-female",
            Self::TeenMale => "teen-male",
            Self::TeenFemale => "teen-female",
            Self::OlderBrother => "older-brother",
            Self::OlderSister => "older-sister",
            Self::YoungerBrother => "younger-brother",
            Self::YoungerSister => "younger-sister",
            Self::Chaotic => "chaotic",
            Self::Dominant => "dominant",
            Self::Aristocratic => "aristocratic",
            Self::Cold => "cold",
            Self::Mischievous => "mischievous",
            Self::Strict => "strict",
            Self::Energetic => "energetic",
            Self::Lazy => "lazy",
            Self::Dramatic => "dramatic",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|persona| persona.id() == id)
    }

    /// Whether it is somebody young or a brother or sister.
    pub const fn is_minor_or_family(self) -> bool {
        matches!(
            self,
            Self::TeenMale
                | Self::TeenFemale
                | Self::OlderBrother
                | Self::OlderSister
                | Self::YoungerBrother
                | Self::YoungerSister
        )
    }
}

/// Whom Himeko plays for somebody who asked for it. Only ever for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Girlfriend,
    Boyfriend,
}

/// How answers are worded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    #[default]
    Auto,
    Casual,
    Formal,
    Concise,
    Detailed,
    Academic,
}

impl Style {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Casual,
        Self::Formal,
        Self::Concise,
        Self::Detailed,
        Self::Academic,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Casual => "casual",
            Self::Formal => "formal",
            Self::Concise => "concise",
            Self::Detailed => "detailed",
            Self::Academic => "academic",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.id() == id)
    }
}

/// Percent of normal speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Speed(u16);

impl Speed {
    pub const MIN: u16 = 25;
    pub const MAX: u16 = 200;

    pub const fn from_percent(percent: u16) -> Option<Self> {
        if percent >= Self::MIN && percent <= Self::MAX {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// `1.25`; more than two decimals are refused instead of rounded.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_end_matches(['x', 'X']).replace(',', ".");
        let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
        if part.len() > 2
            || !(whole.to_owned() + part)
                .bytes()
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let part = format!("{part:0<2}").parse::<u16>().ok()?;
        Self::from_percent(
            whole
                .parse::<u16>()
                .ok()?
                .checked_mul(100)?
                .checked_add(part)?,
        )
    }

    pub const fn percent(self) -> u16 {
        self.0
    }

    pub fn factor(self) -> f64 {
        f64::from(self.0) / 100.0
    }
}

impl Default for Speed {
    fn default() -> Self {
        Self(100)
    }
}

impl TryFrom<u16> for Speed {
    type Error = &'static str;

    fn try_from(percent: u16) -> Result<Self, Self::Error> {
        Self::from_percent(percent).ok_or("the speed has to be between 25 and 200 percent")
    }
}

impl From<Speed> for u16 {
    fn from(speed: Speed) -> Self {
        speed.0
    }
}

/// Which text channels are read aloud.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// Only what is asked for, message by message.
    Manual,
    /// The chat of the voice channel.
    VoiceChat,
    /// The channels linked by the server.
    Linked,
    /// The voice chat, linked channels, and any channel that everyone who is
    /// listening can read anyway.
    #[default]
    Combined,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    Disabled,
    Always,
    OnChange,
    #[default]
    Smart,
}

/// When Himeko joins a conversation. It never changes what it may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Participation {
    #[default]
    Explicit,
    Contextual,
    Proactive,
    Natural,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechSettings {
    pub input: Input,
    pub linked_channels: BTreeSet<u64>,
    /// Never read, whatever the other settings say.
    pub excluded_channels: BTreeSet<u64>,
    pub attribution: Attribution,
    /// Seconds of silence after which Smart names the speaker again.
    pub silence: u32,
    /// Longest message in characters. 0 leaves only the safety limit.
    pub max_chars: u32,
    pub gender: Option<Gender>,
    /// Says that somebody used a command instead of skipping it silently.
    pub announce_commands: bool,
    pub rejoin: bool,
    /// Stays in every voice channel without anybody in it. Older settings have
    /// this; `/247` names single channels instead.
    pub always: bool,
    /// Voice channels in which she stays without anybody there.
    pub stay: BTreeSet<u64>,
}

impl SpeechSettings {
    pub fn stays(&self, channel: u64) -> bool {
        self.always || self.stay.contains(&channel)
    }

    /// `occupied` are the channels she is in now: they keep what was set for
    /// the whole server.
    pub fn set_stay(&mut self, channel: u64, stays: bool, occupied: &[u64]) {
        if std::mem::take(&mut self.always) {
            self.stay.extend(occupied);
        }
        if stays {
            self.stay.insert(channel);
        } else {
            self.stay.remove(&channel);
        }
    }

    /// She was dragged elsewhere and stays there instead.
    pub fn move_stay(&mut self, from: u64, to: u64) {
        if self.stay.remove(&from) {
            self.stay.insert(to);
        }
    }
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self {
            input: Input::default(),
            linked_channels: BTreeSet::new(),
            excluded_channels: BTreeSet::new(),
            attribution: Attribution::default(),
            silence: 30,
            max_chars: 0,
            gender: None,
            announce_commands: false,
            rejoin: true,
            always: false,
            stay: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConversationSettings {
    pub participation: Participation,
    /// Where Himeko may speak up unasked. Empty means nowhere.
    pub channels: BTreeSet<u64>,
    /// Added to the persona for this server.
    pub instructions: String,
    /// Whether she may be cheeky here and not only tease gently.
    pub teasing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Greeting {
    pub channel: Option<u64>,
    /// Empty means the default text.
    pub template: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    pub enabled: bool,
    pub rules_channel: Option<u64>,
    /// Channel and what it is for.
    pub guide: BTreeMap<u64, String>,
    /// Answers newcomers' questions from the server's knowledge.
    pub intelligent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSettings {
    pub locale: Option<Locale>,
    pub timezone: Option<String>,
    /// Names of features the server switched off.
    pub disabled: BTreeSet<String>,
    pub speech: SpeechSettings,
    pub conversation: ConversationSettings,
    pub welcome: Greeting,
    pub goodbye: Greeting,
    pub onboarding: Onboarding,
    pub suggestion_channel: Option<u64>,
    /// Map pools by lower-case game name.
    pub maps: BTreeMap<String, Vec<String>>,
}

/// A setting that names channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Welcome,
    Goodbye,
    Rules,
    Suggestions,
    Linked,
    Excluded,
    Stay,
    Conversation,
    Guide,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("it is not a settings file: {0}")]
    Format(String),
    #[error("unknown setting: {0}")]
    Unknown(String),
    #[error("{0} is out of range or too long")]
    Range(&'static str),
}

pub const MAX_TEMPLATE: usize = 1500;
pub const MAX_INSTRUCTIONS: usize = 2000;

impl ServerSettings {
    pub fn is_enabled(&self, feature: Feature) -> bool {
        // Switching administration off would leave no way to switch it on.
        feature == Feature::Administration || !self.disabled.contains(feature.name())
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        let long = |text: &str, limit| text.chars().count() > limit;
        if self.speech.silence > 3600 {
            return Err(Invalid::Range("speech.silence"));
        }
        if self.speech.max_chars > 10_000 {
            return Err(Invalid::Range("speech.max_chars"));
        }
        if self.speech.linked_channels.len() > 50
            || self.speech.excluded_channels.len() > 50
            || self.speech.stay.len() > 50
            || self.conversation.channels.len() > 50
        {
            return Err(Invalid::Range("channels"));
        }
        if long(&self.conversation.instructions, MAX_INSTRUCTIONS) {
            return Err(Invalid::Range("conversation.instructions"));
        }
        if long(&self.welcome.template, MAX_TEMPLATE) || long(&self.goodbye.template, MAX_TEMPLATE)
        {
            return Err(Invalid::Range("template"));
        }
        if self.onboarding.guide.len() > 25
            || self.onboarding.guide.values().any(|text| long(text, 200))
        {
            return Err(Invalid::Range("onboarding.guide"));
        }
        let pool_too_big = |pool: &Vec<String>| {
            pool.len() > 100
                || pool
                    .iter()
                    .any(|map| map.trim().is_empty() || long(map, 60))
        };
        if self.maps.len() > 50 || self.maps.values().any(pool_too_big) {
            return Err(Invalid::Range("maps"));
        }
        if let Some(name) = self
            .disabled
            .iter()
            .find(|name| Feature::from_name(name).is_none())
        {
            return Err(Invalid::Unknown(name.clone()));
        }
        Ok(())
    }

    /// Takes out the channels that are not `here`, such as those of another
    /// server whose settings were imported. Returns how many there were.
    /// Returns the settings that lost a channel, and which one.
    pub fn keep_channels(&mut self, here: impl Fn(u64) -> bool) -> Vec<(Setting, u64)> {
        let mut lost = Vec::new();
        for (setting, channel) in [
            (Setting::Welcome, &mut self.welcome.channel),
            (Setting::Goodbye, &mut self.goodbye.channel),
            (Setting::Rules, &mut self.onboarding.rules_channel),
            (Setting::Suggestions, &mut self.suggestion_channel),
        ] {
            lost.extend(channel.take_if(|id| !here(*id)).map(|id| (setting, id)));
        }
        for (setting, channels) in [
            (Setting::Linked, &mut self.speech.linked_channels),
            (Setting::Excluded, &mut self.speech.excluded_channels),
            (Setting::Stay, &mut self.speech.stay),
            (Setting::Conversation, &mut self.conversation.channels),
        ] {
            lost.extend(
                channels
                    .iter()
                    .filter(|id| !here(**id))
                    .map(|id| (setting, *id)),
            );
            channels.retain(|id| here(*id));
        }
        let guide = &mut self.onboarding.guide;
        lost.extend(
            guide
                .keys()
                .filter(|id| !here(**id))
                .map(|id| (Setting::Guide, *id)),
        );
        guide.retain(|id, _| here(*id));
        lost
    }

    /// Holds no secret: secrets are never part of a server's settings.
    pub fn export(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Reads an exported file and refuses whatever it would have to ignore.
    pub fn import(text: &str) -> Result<Self, Invalid> {
        let given: serde_json::Value =
            serde_json::from_str(text).map_err(|error| Invalid::Format(error.to_string()))?;
        let settings: Self = serde_json::from_value(given.clone())
            .map_err(|error| Invalid::Format(error.to_string()))?;
        settings.validate()?;
        let known =
            serde_json::to_value(&settings).map_err(|error| Invalid::Format(error.to_string()))?;
        match unknown(&given, &known, "") {
            Some(path) => Err(Invalid::Unknown(path)),
            None => Ok(settings),
        }
    }
}

fn unknown(given: &serde_json::Value, known: &serde_json::Value, path: &str) -> Option<String> {
    let known = known.as_object()?;
    let Some(given) = given.as_object() else {
        // A list would be taken for the fields in their order.
        return Some(if path.is_empty() { "[]" } else { path }.to_owned());
    };
    given.iter().find_map(|(key, value)| {
        let path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        match known.get(key) {
            None => Some(path),
            Some(known) => unknown(value, known, &path),
        }
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub locale: Option<Locale>,
    pub timezone: Option<String>,
    pub gender: Option<Gender>,
    pub speed: Speed,
    /// Keeps their messages out of conversations they did not start.
    pub private: bool,
    /// Personal game news go to direct messages only.
    pub news_in_dm: bool,
    /// Version of the AI terms they accepted. Zero is none.
    pub terms: u32,
    pub persona: Persona,
    pub style: Style,
    /// The role and when it ends.
    pub role: Option<(Role, i64)>,
}

impl UserSettings {
    pub fn role_at(&self, now: i64) -> Option<Role> {
        self.role
            .filter(|(_, until)| *until > now)
            .map(|(role, _)| role)
    }

    /// Nobody young and no brother or sister ever plays somebody's partner.
    pub fn persona_at(&self, now: i64) -> Persona {
        if self.role_at(now).is_some() && self.persona.is_minor_or_family() {
            Persona::Default
        } else {
            self.persona
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staying_is_set_for_single_voice_channels() {
        let mut speech = SpeechSettings::default();
        speech.set_stay(1, true, &[1, 2]);
        assert!(speech.stays(1) && !speech.stays(2));
        speech.move_stay(1, 3);
        speech.move_stay(2, 4);
        assert!(!speech.stays(1) && speech.stays(3) && !speech.stays(4));

        // What was set for the whole server lives on where she is.
        let mut old = SpeechSettings {
            always: true,
            ..SpeechSettings::default()
        };
        assert!(old.stays(9));
        old.set_stay(1, false, &[1, 2]);
        assert!(!old.stays(1) && old.stays(2) && !old.stays(9));
    }

    #[test]
    fn a_role_ends_and_is_never_played_by_a_young_persona() {
        for persona in Persona::ALL {
            let user = UserSettings {
                persona,
                role: Some((Role::Girlfriend, 100)),
                ..UserSettings::default()
            };
            assert!(!user.persona_at(99).is_minor_or_family());
            assert_eq!(user.role_at(100), None);
            assert_eq!(user.persona_at(100), persona);
        }
        assert!(
            Persona::TeenMale.is_minor_or_family() && Persona::YoungerSister.is_minor_or_family()
        );
        assert!(!Persona::AdultFemale.is_minor_or_family());
    }

    #[test]
    fn personas_are_stored_by_their_ids() {
        for persona in Persona::ALL {
            let stored = serde_json::to_string(&persona).unwrap();
            assert_eq!(stored, format!("\"{}\"", persona.id()));
            assert_eq!(Persona::from_id(persona.id()), Some(persona));
        }
        for style in Style::ALL {
            assert_eq!(Style::from_id(style.id()), Some(style));
        }
        // Settings from before there were any.
        let old: UserSettings = serde_json::from_str("{}").unwrap();
        assert_eq!((old.persona, old.style), (Persona::Default, Style::Auto));
    }

    #[test]
    fn speeds_are_exact() {
        for (text, percent) in [
            ("1", 100),
            ("0.25", 25),
            ("1,5", 150),
            ("2.00x", 200),
            ("1.05", 105),
        ] {
            assert_eq!(
                Speed::parse(text).map(Speed::percent),
                Some(percent),
                "{text}"
            );
        }
        for text in [
            "0.24", "2.01", "", ".", "-1", "1.255", "nhanh", "1.5.1", "99999999",
        ] {
            assert_eq!(Speed::parse(text), None, "{text}");
        }
        assert!(serde_json::from_str::<Speed>("201").is_err());
    }

    #[test]
    fn languages_fall_back_in_order() {
        use Locale::{En, Vi};
        assert_eq!(Locale::choose(Some(En), Some(Vi), "vi"), En);
        assert_eq!(Locale::choose(None, Some(Vi), "en-US"), Vi);
        assert_eq!(Locale::choose(None, None, "vi"), Vi);
        assert_eq!(Locale::choose(None, None, "fr"), En);
    }

    #[test]
    fn an_export_can_be_imported_again() {
        let mut settings = ServerSettings {
            timezone: Some("Asia/Ho_Chi_Minh".into()),
            ..ServerSettings::default()
        };
        settings
            .speech
            .linked_channels
            .insert(929_418_407_814_787_113);
        settings.speech.excluded_channels.insert(7);
        settings.maps.insert("valorant".into(), vec!["Bind".into()]);
        settings.onboarding.guide.insert(5, "Luật".into());
        assert_eq!(ServerSettings::import(&settings.export()), Ok(settings));
        assert_eq!(ServerSettings::import("{}"), Ok(ServerSettings::default()));
    }

    #[test]
    fn an_import_that_would_lose_something_is_refused() {
        let unknown = |text: &str| ServerSettings::import(text).unwrap_err();
        assert_eq!(
            unknown(r#"{"speech":{"slience":3}}"#),
            Invalid::Unknown("speech.slience".into())
        );
        assert_eq!(
            unknown(r#"{"disabled":["teleport"]}"#),
            Invalid::Unknown("teleport".into())
        );
        assert_eq!(
            unknown(r#"{"speech":{"silence":99999}}"#),
            Invalid::Range("speech.silence")
        );
        assert!(matches!(unknown("[1"), Invalid::Format(_)));
        assert!(matches!(
            unknown(r#"{"speech":{"input":"everything"}}"#),
            Invalid::Format(_)
        ));
    }

    #[test]
    fn administration_cannot_be_switched_off() {
        let disabled = ["administration", "speech"].map(str::to_owned).into();
        let settings = ServerSettings {
            disabled,
            ..ServerSettings::default()
        };
        assert!(
            settings.is_enabled(Feature::Administration) && !settings.is_enabled(Feature::Speech)
        );
    }

    #[test]
    fn channels_of_another_server_are_left_out() {
        let mut settings = ServerSettings::import(
            r#"{"suggestion_channel":4100,"welcome":{"channel":4000},"goodbye":{"channel":0},
                "speech":{"linked_channels":[4000,4101]},"conversation":{"channels":[4102]},
                "onboarding":{"rules_channel":4103,"guide":{"4000":"a","4104":"b"}}}"#,
        )
        .unwrap();
        let lost = settings.keep_channels(|id| id == 4000);
        assert_eq!(lost.len(), 6);
        assert!(lost.iter().all(|(_, id)| *id != 4000));
        assert!(settings.keep_channels(|id| id == 4000).is_empty());
        assert_eq!(settings.welcome.channel, Some(4000));
        assert_eq!(settings.suggestion_channel, None);
        assert_eq!(settings.goodbye.channel, None);
        assert_eq!(settings.speech.linked_channels, BTreeSet::from([4000]));
        assert_eq!(settings.onboarding.guide.len(), 1);
    }

    #[test]
    fn a_list_is_no_settings_file() {
        for text in [
            "[]",
            r#"["en","Asia/Tokyo"]"#,
            r#"{"speech":[]}"#,
            r#"{"welcome":[4000]}"#,
            r#"{"maps":{"valorant":[" "]}}"#,
        ] {
            assert!(ServerSettings::import(text).is_err(), "{text}");
        }
        let settings = ServerSettings::default();
        assert_eq!(ServerSettings::import(&settings.export()), Ok(settings));
    }
}
