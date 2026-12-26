//! Telling flooding from feeling.
//!
//! "huhuhuhu" and ":)))))))" are how people write emotion, so what counts is
//! not repetition by itself but how much of the listeners' time somebody takes
//! while saying nothing new.

use std::collections::VecDeque;

use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Seconds looked back.
    pub window: i64,
    pub messages: usize,
    /// The same message again, however it is stretched or decorated.
    pub repeats: usize,
    /// Characters of speech.
    pub speech: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            window: 20,
            messages: 12,
            repeats: 5,
            speech: 1200,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    /// Dropped without a penalty: the first time may be a slip.
    Warned,
    /// The same, because of its length.
    TooLong,
    Flooding,
}

#[derive(Debug)]
struct Heard {
    at: i64,
    essence: String,
    cost: usize,
}

/// What one person said lately. Kept in memory only.
#[derive(Debug, Default)]
pub struct Watch {
    heard: VecDeque<Heard>,
    warned: Option<i64>,
}

/// A warning is remembered this long, in seconds.
const MEMORY: i64 = 120;

impl Watch {
    /// `raw` is what was written, `spoken` what would be read aloud.
    pub fn hear(&mut self, now: i64, raw: &str, spoken: &str, limits: &Limits) -> Verdict {
        while self
            .heard
            .front()
            .is_some_and(|old| now - old.at >= limits.window)
        {
            self.heard.pop_front();
        }
        let essence = essence(raw);
        let feeling = is_feeling(&essence);
        let cost = spoken.graphemes(true).count();
        // Laughing along is cheap to hear, so it may go on for longer.
        let patience = if feeling { 2 } else { 1 };
        let same = self
            .heard
            .iter()
            .filter(|old| old.essence == essence)
            .count()
            + 1;
        let total = self.heard.iter().map(|old| old.cost).sum::<usize>() + cost;
        let repeats = same > limits.repeats * patience
            || self.heard.len() + 1 > limits.messages * patience
            || pads_itself(spoken, if feeling { 200 } else { 40 });
        // One long message is a story, not a flood, and a few words after it
        // are none either.
        let long = !self.heard.is_empty() && total > limits.speech && cost > limits.speech / 10;

        // Bounded even if the limits are set very high.
        if self.heard.len() >= 64 {
            self.heard.pop_front();
        }
        self.heard.push_back(Heard {
            at: now,
            essence,
            cost,
        });
        if !repeats && !long {
            return Verdict::Fine;
        }
        let again = self.warned.is_some_and(|at| now - at < MEMORY);
        self.warned = Some(now);
        if again {
            Verdict::Flooding
        } else if long && !repeats {
            Verdict::TooLong
        } else {
            Verdict::Warned
        }
    }

    /// Whether nothing here matters any more.
    pub fn is_stale(&self, now: i64) -> bool {
        let recent = self.heard.back().is_some_and(|last| now - last.at < MEMORY);
        !recent && self.warned.is_none_or(|at| now - at >= MEMORY)
    }
}

/// The message without case, spacing, punctuation and stretching.
fn essence(text: &str) -> String {
    let letters: Vec<char> = text
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect();
    if letters.is_empty() {
        return text
            .chars()
            .find(|c| !c.is_whitespace())
            .into_iter()
            .collect();
    }
    let mut out = letters.clone();
    out.dedup();
    // `hahaha` is `ha`; numbers are left alone.
    if !letters.iter().any(|c| c.is_numeric()) {
        for unit in 1..=3 {
            if out.len() > unit * 2 && out.iter().zip(out.iter().skip(unit)).all(|(a, b)| a == b) {
                out.truncate(unit);
                break;
            }
        }
        return out.into_iter().collect();
    }
    letters.into_iter().collect()
}

fn is_feeling(essence: &str) -> bool {
    essence.chars().count() <= 3 && !essence.chars().any(char::is_numeric)
}

/// One message that says the same words over and over at length.
fn pads_itself(spoken: &str, long: usize) -> bool {
    let words: Vec<String> = spoken.split_whitespace().map(str::to_lowercase).collect();
    if words.len() < long {
        return false;
    }
    let mut different = words.clone();
    different.sort_unstable();
    different.dedup();
    different.len() * 8 <= words.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(watch: &mut Watch, at: i64, text: &str) -> Verdict {
        watch.hear(at, text, text, &Limits::default())
    }

    #[test]
    fn emotion_is_not_flooding() {
        let mut watch = Watch::default();
        for (at, text) in [
            "huhuhuhuhu",
            "huhu",
            "trời ơi",
            "aaaaaaaaaa",
            ":)))))))",
            "hahahahaha",
            "haha",
            "HAHAHA",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(say(&mut watch, at as i64, text), Verdict::Fine, "{text}");
        }
    }

    #[test]
    fn a_lively_talk_is_not_flooding() {
        let mut watch = Watch::default();
        for at in 0..60 {
            assert_eq!(
                say(&mut watch, at * 2, &format!("câu chuyện thứ {at} kể tiếp")),
                Verdict::Fine
            );
        }
    }

    #[test]
    fn the_same_message_is_warned_about_and_then_punished() {
        let mut watch = Watch::default();
        let decorated = ["mua đi", "MUA ĐI", "mua đi!!!", "m u a đ i", "muaaa điii"];
        for (at, text) in decorated.iter().enumerate() {
            assert_eq!(say(&mut watch, at as i64, text), Verdict::Fine);
        }
        assert_eq!(say(&mut watch, 6, "mua đi"), Verdict::Warned);
        assert_eq!(say(&mut watch, 7, "mua đi"), Verdict::Flooding);
    }

    #[test]
    fn a_warning_is_forgotten_in_time() {
        let mut watch = Watch::default();
        for at in 0..6 {
            say(&mut watch, at, "mua đi");
        }
        for at in 300..305 {
            assert_eq!(say(&mut watch, at, "mua đi"), Verdict::Fine);
        }
        assert_eq!(say(&mut watch, 305, "mua đi"), Verdict::Warned);
        assert!(!watch.is_stale(306) && watch.is_stale(306 + MEMORY));
    }

    #[test]
    fn long_padding_and_walls_of_text_are_caught() {
        let mut watch = Watch::default();
        assert_eq!(say(&mut watch, 0, &"spam nè ".repeat(30)), Verdict::Warned);
        let mut watch = Watch::default();
        let wall = |n: usize| {
            (0..100)
                .map(|i| format!("từ{}", i * n))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(say(&mut watch, 0, &wall(3)), Verdict::Fine);
        assert_eq!(say(&mut watch, 1, &wall(7)), Verdict::Fine);
        assert_eq!(say(&mut watch, 2, &wall(11)), Verdict::TooLong);
        assert_eq!(say(&mut watch, 3, &wall(13)), Verdict::Flooding);
    }

    #[test]
    fn different_numbers_are_different_messages() {
        assert_ne!(essence("phòng 11"), essence("phòng 1"));
        assert_eq!(essence("haaaaha ha"), "ha");
    }

    #[test]
    fn a_few_words_after_a_story_are_heard() {
        let mut watch = Watch::default();
        let story: Vec<String> = (0..600).map(|i| format!("từ{i}")).collect();
        assert_eq!(say(&mut watch, 0, &story.join(" ")), Verdict::Fine);
        for (at, text) in ["hay không", "kể tiếp nhé", "mọi người thấy sao"]
            .iter()
            .enumerate()
        {
            assert_eq!(
                say(&mut watch, at as i64 + 1, text),
                Verdict::Fine,
                "{text}"
            );
        }
    }

    #[test]
    fn one_long_message_is_no_flood() {
        let story: Vec<String> = (0..600).map(|i| format!("từ{i}")).collect();
        assert_eq!(
            say(&mut Watch::default(), 0, &story.join(" ")),
            Verdict::Fine
        );
        assert_eq!(
            say(&mut Watch::default(), 0, &"ha ".repeat(45)),
            Verdict::Fine
        );
        assert_eq!(
            say(&mut Watch::default(), 0, &"ha ".repeat(900)),
            Verdict::Warned
        );
    }
}
