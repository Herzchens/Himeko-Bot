//! Messages that are commands for other bots.

use std::collections::{HashMap, HashSet};

/// The sign in front of a command, such as `!` in `!play` or `h.` in `h.help`.
/// Only signs that people do not start sentences with.
fn candidate(message: &str) -> Option<&str> {
    let word = message.split_whitespace().next()?;
    let end = word
        .char_indices()
        .take(4)
        .filter(|(_, c)| c.is_ascii_punctuation())
        .last()?
        .0
        + 1;
    let (prefix, name) = word.split_at(end);
    let letters = prefix.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let clean = prefix
        .chars()
        .all(|c| c.is_ascii_punctuation() || c.is_ascii_alphabetic());
    // Mentions, emoji, markup and quotes are ordinary writing.
    let writing = prefix.contains([
        '<', '>', ':', '*', '_', '~', '`', '|', '"', '\'', '(', '[', '@', '#',
    ]);
    // `;p` and `=D` are faces.
    let face = name.len() == 1 && prefix.contains([';', '=', '^']);
    let command = !name.is_empty()
        && !face
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (clean && !writing && letters <= 2 && command).then_some(prefix)
}

/// Whether the message uses one of the known prefixes.
pub fn is_command<'a>(message: &str, prefixes: impl IntoIterator<Item = &'a str>) -> bool {
    prefixes.into_iter().any(|prefix| {
        !prefix.is_empty()
            && message
                .get(..prefix.len())
                .filter(|start| start.eq_ignore_ascii_case(prefix))
                .and_then(|_| message[prefix.len()..].chars().next())
                .is_some_and(char::is_alphanumeric)
    })
}

/// Signs that well-known bots answer to unless a server changed them: Serenya,
/// Jockie Music, Karuta, Tatsu, Pokétwo, Carl-bot, Dyno, Mudae and Mimi.
pub const COMMON: &[&str] = &["s.", "m!", "k!", "t!", "p!", "!", "?", "$", "."];

/// OwO and EPIC RPG are called by a word, which is ordinary writing as well.
/// Only their own commands after it count.
const WORDS: &[(&[&str], &[&str])] = &[
    (
        &["owo", "o"],
        &[
            "h",
            "hunt",
            "b",
            "battle",
            "z",
            "zoo",
            "s",
            "slots",
            "w",
            "weapon",
            "weapons",
            "cf",
            "coinflip",
            "bj",
            "blackjack",
            "cash",
            "cowoncy",
            "pray",
            "curse",
            "daily",
            "sell",
            "sac",
            "sacrifice",
            "inv",
            "inventory",
            "lb",
            "lootbox",
            "wc",
            "crate",
            "weaponcrate",
            "hb",
            "huntbot",
            "autohunt",
            "cl",
            "checklist",
            "quest",
            "cookie",
            "give",
            "equip",
            "team",
            "teams",
            "shop",
            "buy",
            "profile",
            "lvl",
            "level",
            "lottery",
            "dex",
            "owodex",
            "marry",
            "ws",
            "weaponshards",
            "dismantle",
            "upgrade",
            "rename",
            "help",
        ],
    ),
    (
        &["rpg"],
        &[
            "start",
            "help",
            "hunt",
            "adventure",
            "profile",
            "inventory",
            "quest",
            "chop",
            "fish",
            "pickup",
            "mine",
            "craft",
            "recipes",
            "guild",
            "cook",
            "enchant",
        ],
    ),
];

/// Whether a well-known bot is meant, before anything was learned.
pub fn is_common(message: &str) -> bool {
    let mut words = message.split_whitespace().map(str::to_lowercase);
    let Some(first) = words.next() else {
        return false;
    };
    let second = words.next();
    let called = WORDS.iter().any(|(names, commands)| {
        let after = |command: &str| commands.contains(&command);
        // `owo` alone is an answer to the bot too, and `owohunt` works.
        (names.contains(&first.as_str()) && second.as_deref().map_or(names.contains(&"owo"), after))
            || first
                .strip_prefix("owo")
                .is_some_and(|rest| names.contains(&"owo") && after(rest))
    });
    let signed = candidate(message).is_some_and(|prefix| {
        COMMON.iter().any(|common| common.eq_ignore_ascii_case(prefix))
            // `$100` and `.5` are amounts.
            && message.trim_start()[prefix.len()..].starts_with(|c: char| c.is_ascii_alphabetic())
    });
    called || signed || is_request(message)
}

/// A command with nothing but a link, such as `s.p https://…`. Nobody misses
/// it, so this is skipped before its prefix is known.
fn is_request(message: &str) -> bool {
    let mut words = message.split_whitespace().skip(1);
    let link = words.next().is_some_and(|word| {
        let word = word.trim_start_matches('<');
        word.starts_with("https://") || word.starts_with("http://")
    });
    link && words.next().is_none() && candidate(message).is_some()
}

/// Learns from bots that reply to messages with the same prefix.
#[derive(Debug, Default)]
pub struct Learner {
    /// By server, bot and prefix: the different commands that were answered.
    seen: HashMap<(u64, u64, String), HashSet<u64>>,
    /// By channel: the last message of a person, if it looks like a command.
    last: HashMap<u64, (u64, String, i64)>,
}

/// So many answered messages are needed.
const EVIDENCE: usize = 3;
/// Seconds in which a bot answers a command.
const SOON: i64 = 5;

impl Learner {
    /// A person wrote something.
    pub fn wrote(&mut self, channel: u64, id: u64, message: &str, at: i64) {
        if self.last.len() >= 2000 {
            self.last.clear();
        }
        if candidate(message).is_some() {
            // The command is enough, not what it was about.
            let command = message.split_whitespace().next().unwrap_or_default();
            self.last.insert(channel, (id, command.to_owned(), at));
        } else {
            self.last.remove(&channel);
        }
    }

    /// A bot wrote something without saying what it answers.
    pub fn followed(&mut self, server: u64, channel: u64, bot: u64, at: i64) -> Option<String> {
        let (id, command, asked) = self.last.get(&channel)?.clone();
        (0..=SOON)
            .contains(&(at - asked))
            .then(|| self.answered(server, bot, id, &command))?
    }

    /// A bot replied to `message`. Returns the prefix once it is certain.
    pub fn answered(
        &mut self,
        server: u64,
        bot: u64,
        message_id: u64,
        message: &str,
    ) -> Option<String> {
        let prefix = candidate(message)?.to_ascii_lowercase();
        if self.seen.len() >= 2000 {
            self.seen.clear();
        }
        let key = (server, bot, prefix.clone());
        let messages = self.seen.entry(key.clone()).or_default();
        messages.insert(message_id);
        if messages.len() < EVIDENCE {
            return None;
        }
        self.seen.remove(&key);
        Some(prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_things_that_look_like_commands_teach_a_prefix() {
        for (message, prefix) in [
            ("!play abc", "!"),
            ("h.help", "h."),
            ("m!skip", "m!"),
            ("?rank", "?"),
            ("$$roll 3", "$$"),
            ("s.p https://youtu.be/x", "s."),
            ("!p", "!"),
        ] {
            assert_eq!(candidate(message), Some(prefix), "{message}");
        }
        for message in [
            "xin chào",
            "<@123> hi",
            ":smile: ok",
            "...",
            "!!!",
            "- một",
            "**đậm**",
            "?",
            "",
            "https://a.b",
            "@all vào",
            "ok.rồi nhé",
            ";p",
            "=D",
        ] {
            assert_eq!(candidate(message), None, "{message}");
        }
    }

    #[test]
    fn one_answer_is_not_enough() {
        let mut learner = Learner::default();
        assert_eq!(learner.answered(1, 9, 1, "!play"), None);
        // The same message again proves nothing.
        assert_eq!(learner.answered(1, 9, 1, "!play"), None);
        assert_eq!(learner.answered(1, 9, 2, "!skip"), None);
        assert_eq!(learner.answered(2, 9, 3, "!skip"), None);
        assert_eq!(learner.answered(1, 9, 3, "!stop now"), Some("!".into()));
    }

    #[test]
    fn a_bot_that_answers_without_a_reply_teaches_too() {
        let mut learner = Learner::default();
        let round = |learner: &mut Learner, id: u64, text: &str, wait: i64| {
            let at = i64::try_from(id).unwrap() * 100;
            learner.wrote(5, id, text, at);
            learner.followed(1, 5, 9, at + wait)
        };
        assert_eq!(round(&mut learner, 1, "s.p https://a.b", 1), None);
        assert_eq!(round(&mut learner, 2, "s.p https://a.b", 2), None);
        // Too late to be an answer, and no command at all.
        assert_eq!(round(&mut learner, 3, "s.p https://a.b", 30), None);
        assert_eq!(round(&mut learner, 4, "chào cả nhà", 1), None);
        // Somebody wrote something else in between.
        learner.wrote(5, 5, "s.skip", 1000);
        learner.wrote(5, 6, "hay quá", 1000);
        assert_eq!(learner.followed(1, 5, 9, 1001), None);
        assert_eq!(round(&mut learner, 7, "s.skip", 1), Some("s.".into()));
    }

    #[test]
    fn a_command_with_nothing_but_a_link_is_known_at_once() {
        for command in ["s.p https://youtu.be/x", "!play <https://a.b/c>"] {
            assert!(is_request(command), "{command}");
        }
        for writing in [
            "s.p",
            "xem https://a.b",
            "https://a.b https://a.b",
            "s.p https://a.b hay lắm nè",
            "ừ. https://a.b",
        ] {
            assert!(!is_request(writing), "{writing}");
        }
    }

    #[test]
    fn well_known_bots_are_recognized_without_learning() {
        for command in [
            "s.p https://youtu.be/x",
            "S.skip",
            "m!p lofi",
            "k!drop",
            "$wa",
            "!play x",
            ".setwordchain vi",
            "owo",
            "OwO",
            "O",
            "OwO hunt",
            "owoh",
            "o h",
            "O cash",
            "o cf 100",
            "rpg hunt",
        ] {
            assert!(is_common(command), "{command}");
        }
        for writing in [
            "o đi đâu đấy",
            "o ơi",
            "owo dễ thương quá",
            "rpg",
            "rpg hay nhỉ",
            "$100 lận",
            "...",
            "?",
            "?đâu",
            "!!",
            ".5 điểm",
            "ok",
            "ok.rồi nhé",
            "- một",
            "",
        ] {
            assert!(!is_common(writing), "{writing}");
        }
    }

    #[test]
    fn known_prefixes_need_a_command_after_them() {
        assert!(is_command("!play x", ["!"]) && is_command("H.help", ["h."]));
        assert!(
            !is_command("! wow", ["!"]) && !is_command("!!", ["!"]) && !is_command("chào", ["!"])
        );
        assert!(!is_command("đ", ["!!"]) && !is_command("x", [""]));
    }
}
