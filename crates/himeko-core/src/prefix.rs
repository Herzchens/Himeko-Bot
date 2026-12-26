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
    let command = name.len() >= 2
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

/// Learns from bots that reply to messages with the same prefix.
#[derive(Debug, Default)]
pub struct Learner {
    /// By server, bot and prefix: the different commands that were answered.
    seen: HashMap<(u64, u64, String), HashSet<u64>>,
}

/// So many answered messages are needed.
const EVIDENCE: usize = 3;

impl Learner {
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
    fn known_prefixes_need_a_command_after_them() {
        assert!(is_command("!play x", ["!"]) && is_command("H.help", ["h."]));
        assert!(
            !is_command("! wow", ["!"]) && !is_command("!!", ["!"]) && !is_command("chào", ["!"])
        );
        assert!(!is_command("đ", ["!!"]) && !is_command("x", [""]));
    }
}
