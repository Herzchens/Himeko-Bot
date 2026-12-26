//! The owner's abbreviations.

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

/// A piece of the text after symbols and phrases have been looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    /// Written out by the owner; not looked up again.
    Fixed(&'a str),
}

#[derive(Debug, Clone, Default)]
pub struct Dictionary {
    /// Single words, looked up once the language around them is known.
    words: HashMap<String, String>,
    /// Emoticons and phrases, longest first, replaced wherever they stand.
    symbols: Vec<(Vec<char>, String)>,
}

/// An abbreviation given with two different meanings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub key: String,
    pub dropped: String,
    pub kept: String,
}

impl Dictionary {
    /// Later entries win, as they always have in the configuration file. The
    /// meanings that lose are returned so that they can be reported.
    pub fn new<K, V>(entries: impl IntoIterator<Item = (K, V)>) -> (Self, Vec<Conflict>)
    where
        K: AsRef<str>,
        V: Into<String>,
    {
        let mut all = HashMap::<String, String>::new();
        let mut conflicts = Vec::new();
        for (key, value) in entries {
            let key = normal_key(key.as_ref());
            let value = value.into();
            if key.is_empty() {
                continue;
            }
            if let Some(old) = all.insert(key.clone(), value.clone())
                && old != value
            {
                conflicts.push(Conflict {
                    key,
                    dropped: old,
                    kept: value,
                });
            }
        }
        let (words, symbols): (HashMap<_, _>, HashMap<_, _>) = all
            .into_iter()
            .partition(|(key, _)| key.chars().all(is_word));
        let mut symbols: Vec<(Vec<char>, String)> = symbols
            .into_iter()
            .map(|(key, value)| (key.chars().collect(), value))
            .collect();
        symbols.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        (Self { words, symbols }, conflicts)
    }

    pub fn len(&self) -> usize {
        self.words.len() + self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The meaning of one word, capitalised like the word itself.
    pub fn word(&self, word: &str) -> Option<String> {
        let meaning = self.words.get(&word.to_lowercase())?;
        let mut letters = word.chars();
        if letters.next().is_some_and(char::is_uppercase) {
            let mut rest = meaning.chars();
            let first = rest.next()?;
            return Some(first.to_uppercase().chain(rest).collect());
        }
        Some(meaning.clone())
    }

    /// Cuts out emoticons and phrases.
    pub fn parts<'a>(&'a self, text: &'a str) -> Vec<Part<'a>> {
        let mut parts = Vec::new();
        let mut start = 0;
        let mut at = 0;
        let mut previous = None::<char>;
        while let Some(current) = text[at..].chars().next() {
            if let Some((used, value)) = self.symbol(&text[at..], previous) {
                if start < at {
                    parts.push(Part::Text(&text[start..at]));
                }
                parts.push(Part::Fixed(value));
                at += used;
                start = at;
                previous = text[..at].chars().next_back();
                continue;
            }
            at += current.len_utf8();
            previous = Some(current);
        }
        if start < text.len() {
            parts.push(Part::Text(&text[start..]));
        }
        parts
    }

    fn symbol(&self, rest: &str, previous: Option<char>) -> Option<(usize, &str)> {
        self.symbols.iter().find_map(|(key, value)| {
            // `:3` is a face, but not in `12:30`.
            let bounded = key.iter().any(|c| is_word(*c));
            if bounded && previous.is_some_and(is_word) {
                return None;
            }
            let mut used = 0;
            let mut source = rest.chars();
            for wanted in key {
                let found = source.next()?;
                if !found.to_lowercase().eq(wanted.to_lowercase()) {
                    return None;
                }
                used += found.len_utf8();
            }
            let next = rest[used..].chars().next();
            if bounded {
                return next
                    .is_none_or(|c| !is_word(c))
                    .then_some((used, value.as_str()));
            }
            // `:))))` is `:))` laughed longer.
            let last = *key.last()?;
            let repeated: usize = rest[used..]
                .chars()
                .take_while(|c| *c == last)
                .map(char::len_utf8)
                .sum();
            Some((used + repeated, value.as_str()))
        })
    }
}

/// How a key is stored: case and outer or doubled spaces do not matter.
pub fn normal_key(key: &str) -> String {
    let key: String = key.nfc().collect();
    super::squeeze(&key).to_lowercase()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary(entries: &[(&str, &str)]) -> Dictionary {
        Dictionary::new(entries.iter().copied()).0
    }

    #[test]
    fn the_later_of_two_meanings_wins_and_the_other_is_reported() {
        let (dictionary, conflicts) = Dictionary::new([
            ("đm", "một"),
            ("ko", "không"),
            ("ĐM", "hai"),
            ("Ko", "không"),
        ]);
        assert_eq!(dictionary.word("đm").as_deref(), Some("hai"));
        let lost = Conflict {
            key: "đm".into(),
            dropped: "một".into(),
            kept: "hai".into(),
        };
        assert_eq!(conflicts, [lost]);
        assert_eq!(dictionary.len(), 2);
    }

    #[test]
    fn words_keep_their_capital() {
        let dictionary = dictionary(&[("ko", "không"), ("đc", "được")]);
        assert_eq!(dictionary.word("Ko").as_deref(), Some("Không"));
        assert_eq!(dictionary.word("Đc").as_deref(), Some("Được"));
        assert_eq!(dictionary.word("oko"), None);
    }

    #[test]
    fn emoticons_match_the_longest_key_and_swallow_repeats() {
        let dictionary = dictionary(&[(":)", "cười"), (":)))", "cười to")]);
        let parts = |text| {
            dictionary
                .parts(text)
                .into_iter()
                .map(|p| format!("{p:?}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parts("chứ:))))))"),
            [r#"Text("chứ")"#, r#"Fixed("cười to")"#]
        );
        assert_eq!(parts(":) a"), [r#"Fixed("cười")"#, r#"Text(" a")"#]);
    }

    #[test]
    fn a_face_with_a_digit_is_not_found_inside_a_time() {
        let dictionary = dictionary(&[(":3", "mặt mèo")]);
        assert_eq!(dictionary.parts("12:30"), [Part::Text("12:30")]);
        assert_eq!(dictionary.parts("12:3"), [Part::Text("12:3")]);
        assert_eq!(
            dictionary.parts("hi :3"),
            [Part::Text("hi "), Part::Fixed("mặt mèo")]
        );
    }

    #[test]
    fn meanings_are_not_looked_up_again() {
        let dictionary = dictionary(&[(":v", ":3 cười"), (":3", "mèo")]);
        assert_eq!(dictionary.parts(":v"), [Part::Fixed(":3 cười")]);
    }

    #[test]
    fn phrases_need_whole_words() {
        let dictionary = dictionary(&[("rank  up", "lên hạng")]);
        assert_eq!(
            dictionary.parts("Rank up đi"),
            [Part::Fixed("lên hạng"), Part::Text(" đi")]
        );
        assert_eq!(dictionary.parts("rank upper"), [Part::Text("rank upper")]);
    }
}
