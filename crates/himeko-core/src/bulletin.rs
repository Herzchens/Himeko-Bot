//! Game news: what is tracked, how it is sorted, and when to look again.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Code,
    News,
    Event,
    Reward,
    FreeGame,
    Update,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::Code,
        Self::News,
        Self::Event,
        Self::Reward,
        Self::FreeGame,
        Self::Update,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::News => "news",
            Self::Event => "event",
            Self::Reward => "reward",
            Self::FreeGame => "free_game",
            Self::Update => "update",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.name() == name)
    }
}

/// Every game and platform of the catalog, in order of priority.
pub const GAMES: &[(&str, &str)] = &[
    ("genshin", "Genshin Impact"),
    ("hsr", "Honkai: Star Rail"),
    ("zzz", "Zenless Zone Zero"),
    ("hi3", "Honkai Impact 3rd"),
    ("tot", "Tears of Themis"),
    ("petit_planet", "Petit Planet"),
    ("wuwa", "Wuthering Waves"),
    ("pgr", "Punishing: Gray Raven"),
    ("lol", "League of Legends"),
    ("valorant", "VALORANT"),
    ("tft", "Teamfight Tactics"),
    ("wild_rift", "Wild Rift"),
    ("lor", "Legends of Runeterra"),
    ("2xko", "2XKO"),
    ("riftbound", "Riftbound"),
    ("lien_quan", "Liên Quân Mobile"),
    ("free_fire", "Free Fire"),
    ("pubgm", "PUBG Mobile"),
    ("fc_online", "FC Online"),
    ("arknights", "Arknights"),
    ("endfield", "Arknights: Endfield"),
    ("blue_archive", "Blue Archive"),
    ("nikke", "GODDESS OF VICTORY: NIKKE"),
    ("reverse_1999", "Reverse: 1999"),
    ("umamusume", "Umamusume: Pretty Derby"),
    ("steam", "Steam"),
    ("epic", "Epic Games Store"),
    ("gog", "GOG"),
    ("twitch_drops", "Twitch Drops"),
    ("warframe", "Warframe"),
    ("fortnite", "Fortnite"),
    ("overwatch", "Overwatch"),
    ("minecraft", "Minecraft"),
];

pub fn game_name(id: &str) -> Option<&'static str> {
    GAMES
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, name)| *name)
}

/// By ID or by name, however it is written.
pub fn find_game(text: &str) -> Option<&'static str> {
    let plain = |text: &str| {
        crate::search::fold(text)
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let wanted = plain(text);
    GAMES
        .iter()
        .find(|(id, name)| plain(id) == wanted || plain(name) == wanted)
        .map(|(id, _)| *id)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub game: String,
    pub category: Category,
    /// Stays the same when the text is corrected. For codes, the code itself.
    pub identity: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The name of the source that said so.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<i64>,
}

impl Item {
    /// Changes only with what a reader would notice.
    pub fn fingerprint(&self) -> String {
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = format!(
            "{}\0{}\0{:?}\0{:?}\0{:?}",
            words(&self.title),
            words(&self.summary),
            self.url,
            self.starts,
            self.ends
        );
        Sha256::digest(text)
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Worth telling at once, even to those who chose a digest with exceptions.
    pub fn is_urgent(&self, now: i64) -> bool {
        matches!(self.category, Category::Code | Category::FreeGame)
            || self
                .ends
                .is_some_and(|ends| (now..now + 86_400).contains(&ends))
    }
}

/// Sorts an announcement by the words of its title.
pub fn classify(title: &str) -> Category {
    let title = title.to_lowercase();
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let line = format!(" {} ", words.join(" "));
    let has = |known: &[&str]| known.iter().any(|word| line.contains(&format!(" {word} ")));
    if has(&[
        "gift",
        "gifts",
        "giveaway",
        "free",
        "coupon",
        "giftcode",
        "login bonus",
        "quà",
        "tặng",
        "miễn phí",
    ]) {
        Category::Reward
    } else if has(&[
        "event",
        "events",
        "warp",
        "celebration",
        "contest",
        "anniversary",
        "sự kiện",
        "giải đấu",
        "cuộc thi",
    ]) {
        Category::Event
    } else if has(&[
        "update",
        "updates",
        "patch",
        "version",
        "ver",
        "maintenance",
        "hotfix",
        "known issues",
        "cập nhật",
        "bảo trì",
        "phiên bản",
    ]) {
        Category::Update
    } else {
        Category::News
    }
}

/// Seconds until a source should be asked again.
///
/// Around known times, and around the time of day at which it published
/// before, it is asked as often as it permits. Otherwise the longer it has been
/// quiet, the less often, but never less than every `slowest` seconds.
pub fn wait(now: i64, fastest: i64, slowest: i64, published: &[i64], known: &[i64]) -> i64 {
    const DAY: i64 = 86_400;
    let near_known = known.iter().any(|at| (at - 120..=at + 1800).contains(&now));
    let same_time = published
        .iter()
        // Dates without a time say nothing about the time of day.
        .filter(|at| **at % DAY != 0 && (0..14 * DAY).contains(&(now - **at)))
        .filter(|at| {
            let since = (now - **at + 600).rem_euclid(DAY);
            now - **at > DAY / 2 && since <= 1800
        })
        .count();
    let quiet = published
        .iter()
        .map(|at| now - at)
        .filter(|age| *age >= 0)
        .min()
        .unwrap_or(i64::MAX);
    let wait = if near_known || same_time >= 2 {
        fastest
    } else if quiet < 2 * 3600 {
        fastest.saturating_mul(2)
    } else if quiet < DAY {
        slowest / 2
    } else {
        slowest
    };
    let next = known
        .iter()
        .map(|at| at - 120 - now)
        .filter(|left| *left > 0)
        .min()
        .unwrap_or(i64::MAX);
    wait.min(next).clamp(fastest, slowest.max(fastest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_has_33_different_games() {
        let ids: std::collections::BTreeSet<_> = GAMES.iter().map(|(id, _)| id).collect();
        assert_eq!((GAMES.len(), ids.len()), (33, 33));
        assert_eq!(find_game("honkai star rail"), Some("hsr"));
        assert_eq!(find_game("lien quan mobile"), Some("lien_quan"));
        assert_eq!(
            find_game("hsr").and_then(game_name),
            Some("Honkai: Star Rail")
        );
        assert_eq!(find_game("nope"), None);
    }

    #[test]
    fn titles_are_sorted_by_whole_words() {
        for (title, category) in [
            ("Version 7.3 Update Details", Category::Update),
            ("Version 4.8 Event Warp: Phase I", Category::Event),
            ("Christmas Special Coupon Notice!", Category::Reward),
            ("[SỰ KIỆN HÀNG TUẦN] Đại tiệc", Category::Event),
            ("Freedom Wars: a new hero", Category::News),
            ("Nhận quà miễn phí", Category::Reward),
        ] {
            assert_eq!(classify(title), category, "{title}");
        }
    }

    const NOW: i64 = 1_798_000_000;

    #[test]
    fn known_times_are_watched_closely() {
        for (at, expected) in [
            (NOW, 60),
            (NOW + 100, 60),
            (NOW - 1700, 60),
            (NOW - 2000, 600),
            (NOW + 420, 300),
            (NOW + 9000, 600),
        ] {
            assert_eq!(wait(NOW, 60, 600, &[], &[at]), expected, "{}", at - NOW);
        }
    }

    #[test]
    fn the_usual_time_of_day_is_learned() {
        let day = 86_400;
        let usual = [NOW - 7 * day, NOW - 14 * day + 300, NOW - 3 * day - 300];
        assert_eq!(wait(NOW, 60, 600, &usual, &[]), 60);
        assert_eq!(wait(NOW + 3 * 3600, 60, 600, &usual, &[]), 600);
        assert_eq!(wait(NOW, 60, 600, &usual[..1], &[]), 600);
        // Fresh news are often corrected or followed by more.
        assert_eq!(wait(NOW, 60, 600, &[NOW - 60], &[]), 120);
        assert_eq!(wait(NOW, 60, 600, &[NOW - 5 * 3600], &[]), 300);
    }

    #[test]
    fn a_fingerprint_ignores_spacing_and_pictures() {
        let item = Item {
            game: "hsr".into(),
            category: Category::Code,
            identity: "ABC".into(),
            title: "ABC".into(),
            summary: "Jade  x50".into(),
            url: None,
            image: None,
            source: "x".into(),
            published: None,
            starts: None,
            ends: None,
        };
        let same = Item {
            summary: "Jade x50 ".into(),
            image: Some("y".into()),
            ..item.clone()
        };
        let other = Item {
            ends: Some(5),
            ..item.clone()
        };
        assert_eq!(item.fingerprint(), same.fingerprint());
        assert_ne!(item.fingerprint(), other.fingerprint());
        assert!(
            item.is_urgent(0)
                && !Item {
                    category: Category::News,
                    ..item
                }
                .is_urgent(0)
        );
    }
}
