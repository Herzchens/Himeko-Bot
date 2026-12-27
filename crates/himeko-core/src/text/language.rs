//! Which voice reads which words.
//!
//! Evidence is taken from the surest to the weakest: script and Vietnamese
//! marks, words that belong to one language only, neighbours in the same run,
//! and statistics over the whole run. What stays unknown is read as Vietnamese.
//! The spelling is never changed by a guess: only the owner's dictionary
//! rewrites words, and only where the text around them is Vietnamese.

use lingua::{Language as Lingua, LanguageDetector, LanguageDetectorBuilder};
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

use super::dictionary::{Dictionary, Part};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    Vietnamese,
    English,
    Chinese,
    Japanese,
    Korean,
}

impl Language {
    pub const ALL: [Self; 5] = [
        Self::Vietnamese,
        Self::English,
        Self::Chinese,
        Self::Japanese,
        Self::Korean,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::Vietnamese => "vi",
            Self::English => "en",
            Self::Chinese => "zh",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub language: Language,
    pub text: String,
}

/// Words that settle the language. Words both languages use ("a", "no", "to",
/// "me", "ban") are left out on purpose.
const ENGLISH: &[&str] = &[
    "about", "and", "are", "because", "but", "bye", "can't", "does", "don't", "every", "everyone",
    "from", "go", "good", "have", "he", "hello", "how", "i", "i'm", "is", "it", "it's", "just",
    "know", "let's", "lets", "like", "love", "lol", "my", "need", "nice", "not", "now", "of",
    "okay", "or", "our", "people", "please", "she", "should", "some", "sorry", "thank", "thanks",
    "that", "the", "their", "there", "they", "think", "this", "today", "tomorrow", "want", "was",
    "way", "we", "were", "what", "when", "where", "which", "who", "why", "will", "with", "would",
    "wtf", "yes", "you", "your",
];

const VIETNAMESE: &[&str] = &[
    "alo", "biet", "chua", "chung", "cua", "duoc", "gi", "gio", "hom", "khac", "khong", "luon",
    "minh", "moi", "muon", "nao", "nay", "ngay", "nghi", "nguoi", "nhe", "nhieu", "nhu", "nhung",
    "nua", "qua", "roi", "sao", "thoi", "toi", "tui", "va", "vay", "viet", "voi", "vua",
];

/// Laughter and grunts sound the same everywhere and say nothing.
const NEUTRAL: &[&str] = &[
    "ha", "haha", "hahaha", "hehe", "hi", "hihi", "hoho", "huhu", "hmm", "kaka", "keke", "ok",
    "uh", "uhm", "um",
];

/// Abbreviations that are also common words elsewhere; no evidence by themselves.
const WEAK_KEYS: &[&str] = &["cc", "dm", "ms", "no", "ok", "vs"];

pub struct Router {
    detector: LanguageDetector,
}

impl Default for Router {
    fn default() -> Self {
        // The run is Latin by the time statistics are asked.
        let languages = [Lingua::English, Lingua::Vietnamese];
        Self {
            detector: LanguageDetectorBuilder::from_languages(&languages).build(),
        }
    }
}

impl std::fmt::Debug for Router {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Router")
    }
}

impl Router {
    /// Splits `text` by language, expanding abbreviations on the way.
    pub fn route(&self, text: &str, dictionary: &Dictionary) -> Vec<Segment> {
        // Letters may arrive apart from their marks, for example from macOS.
        let text: String = text.nfc().collect();
        let text = super::number::spell(&super::stretch::shorten(&text, dictionary));
        let mut segments = Vec::<Segment>::new();
        for part in dictionary.parts(&text) {
            match part {
                Part::Text(text) => self.island(text, dictionary, &mut segments),
                Part::Fixed(value) => {
                    let language = meaning_language(value);
                    push(&mut segments, language, " ");
                    push(&mut segments, language, value);
                    push(&mut segments, language, " ");
                }
            }
        }
        for segment in &mut segments {
            segment.text = super::squeeze(&segment.text);
        }
        segments.retain(|segment| segment.text.chars().any(char::is_alphanumeric));
        segments
    }

    /// Text between two owner rewrites. Evidence does not cross them.
    fn island(&self, text: &str, dictionary: &Dictionary, out: &mut Vec<Segment>) {
        let mut pieces = tokenize(text);
        for piece in &mut pieces {
            piece.language = evidence(piece, dictionary);
        }
        let words: Vec<usize> = (0..pieces.len())
            .filter(|index| pieces[*index].family.is_some())
            .collect();
        resolve_cjk(&mut pieces, &words);
        self.resolve_latin(&mut pieces, &words);

        // Numbers and anything else unknown read like what stands before them,
        // else like what follows.
        let mut last = None;
        for &index in &words {
            pieces[index].language = pieces[index].language.or(last);
            last = pieces[index].language;
        }
        let first = words.iter().find_map(|index| pieces[*index].language);

        let mut current = first.unwrap_or(Language::Vietnamese);
        for piece in &pieces {
            if piece.family.is_some() {
                current = piece.language.or(first).unwrap_or(Language::Vietnamese);
                if current == Language::Vietnamese
                    && let Some(meaning) = dictionary.word(piece.text)
                {
                    push(out, current, &meaning);
                    continue;
                }
            }
            push(out, current, piece.text);
        }
    }

    fn resolve_latin(&self, pieces: &mut [Piece<'_>], words: &[usize]) {
        let latin: Vec<bool> = pieces
            .iter()
            .map(|piece| matches!(piece.family, Some(Family::Latin | Family::Number)))
            .collect();
        for run in words.chunk_by(|a, b| latin[*a] && latin[*b]) {
            if !run
                .iter()
                .any(|index| pieces[*index].family == Some(Family::Latin))
            {
                continue;
            }
            inherit(pieces, run);
            if run.iter().any(|index| pieces[*index].language.is_none()) {
                let guess = self.guess(pieces, run);
                for index in run {
                    let piece = &mut pieces[*index];
                    piece.language = piece.language.or(guess);
                }
            }
        }
    }

    /// Statistics over a run without a single sure word. Short chat fragments
    /// easily look English, so words that could be unaccented Vietnamese need
    /// much better evidence.
    fn guess(&self, pieces: &[Piece<'_>], run: &[usize]) -> Option<Language> {
        let words: Vec<&str> = run
            .iter()
            .filter(|index| pieces[**index].family == Some(Family::Latin))
            .map(|index| pieces[*index].text)
            .filter(|word| !NEUTRAL.contains(&word.to_lowercase().as_str()))
            .collect();
        if words.is_empty() {
            return None;
        }
        let text = words.join(" ");
        let english = self
            .detector
            .compute_language_confidence(text.as_str(), Lingua::English);
        let foreign = words
            .iter()
            .filter(|word| !could_be_vietnamese(word))
            .count();
        let needed = if foreign * 2 >= words.len() {
            0.56
        } else {
            0.93
        };
        Some(if english >= needed {
            Language::English
        } else {
            Language::Vietnamese
        })
    }
}

fn push(segments: &mut Vec<Segment>, language: Language, text: &str) {
    match segments.last_mut() {
        Some(last) if last.language == language => last.text.push_str(text),
        _ => segments.push(Segment {
            language,
            text: text.to_owned(),
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Latin,
    Han,
    Kana,
    Hangul,
    Number,
    Other,
}

#[derive(Debug)]
struct Piece<'a> {
    text: &'a str,
    /// `None` for spaces and punctuation.
    family: Option<Family>,
    language: Option<Language>,
}

fn family(c: char) -> Option<Family> {
    if c.is_ascii_digit() {
        return Some(Family::Number);
    }
    if matches!(c, 'ー' | '々' | '〆' | 'ヶ') {
        return Some(Family::Kana);
    }
    match c.script() {
        // Combining marks belong to the letter before them.
        Script::Inherited => Some(Family::Latin),
        _ if !c.is_alphanumeric() => None,
        Script::Latin => Some(Family::Latin),
        Script::Han => Some(Family::Han),
        Script::Hiragana | Script::Katakana => Some(Family::Kana),
        Script::Hangul => Some(Family::Hangul),
        Script::Common => Some(Family::Number),
        _ => Some(Family::Other),
    }
}

fn tokenize(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut open = None::<Option<Family>>;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let mut kind = family(c);
        // An apostrophe inside a word belongs to it.
        if matches!(c, '\'' | '’')
            && open == Some(Some(Family::Latin))
            && chars
                .peek()
                .is_some_and(|(_, next)| family(*next) == Some(Family::Latin))
        {
            kind = Some(Family::Latin);
        }
        let joined = match (open, kind) {
            (None, _) => true,
            (Some(None), None) => true,
            // `mp3` and `4k` are one word.
            (Some(Some(Family::Latin)), Some(Family::Latin | Family::Number)) => true,
            (Some(Some(Family::Number)), Some(Family::Latin)) => {
                open = Some(Some(Family::Latin));
                true
            }
            (Some(a), b) => a.is_some() && a == b,
        };
        if !joined {
            pieces.push(Piece {
                text: &text[start..at],
                family: open.flatten(),
                language: None,
            });
            start = at;
            open = Some(kind);
        }
        open = open.or(Some(kind));
    }
    if start < text.len() {
        pieces.push(Piece {
            text: &text[start..],
            family: open.flatten(),
            language: None,
        });
    }
    pieces
}

fn evidence(piece: &Piece<'_>, dictionary: &Dictionary) -> Option<Language> {
    match piece.family? {
        Family::Hangul => Some(Language::Korean),
        Family::Kana => Some(Language::Japanese),
        Family::Han | Family::Number | Family::Other => None,
        Family::Latin => {
            if has_vietnamese_mark(piece.text) {
                return Some(Language::Vietnamese);
            }
            let lower = piece.text.to_lowercase().replace('’', "'");
            if ENGLISH.contains(&lower.as_str()) {
                return Some(Language::English);
            }
            if VIETNAMESE.contains(&lower.as_str()) {
                return Some(Language::Vietnamese);
            }
            // The owner's table is Vietnamese, so its keys are too, unless
            // the word is short or an acronym that means something elsewhere.
            let acronym = lower.len() > 1 && piece.text.chars().all(|c| c.is_ascii_uppercase());
            let weak = lower.chars().count() == 1 || acronym || WEAK_KEYS.contains(&lower.as_str());
            (!weak
                && dictionary
                    .word(piece.text)
                    .is_some_and(|m| meaning_language(&m) == Language::Vietnamese))
            .then_some(Language::Vietnamese)
        }
    }
}

pub(super) fn is_english(word: &str) -> bool {
    ENGLISH.contains(&word.to_lowercase().as_str())
}

/// Whether the spelling itself is Vietnamese, or may be.
pub(super) fn is_vietnamese(word: &str) -> bool {
    has_vietnamese_mark(word) || could_be_vietnamese(word)
}

fn has_vietnamese_mark(text: &str) -> bool {
    const MARKED: &str = "áàảãạăắằẳẵặâấầẩẫậéèẻẽẹêếềểễệíìỉĩịóòỏõọôốồổỗộơớờởỡợúùủũụưứừửữựýỳỷỹỵđ";
    text.chars().flat_map(char::to_lowercase).any(|c| {
        MARKED.contains(c)
            || matches!(
                c,
                '\u{0300}' | '\u{0301}' | '\u{0303}' | '\u{0309}' | '\u{0323}' | '\u{031b}'
            )
    })
}

fn meaning_language(meaning: &str) -> Language {
    let mut han = false;
    for c in meaning.chars() {
        match family(c) {
            Some(Family::Hangul) => return Language::Korean,
            Some(Family::Kana) => return Language::Japanese,
            Some(Family::Han) => han = true,
            _ => {}
        }
    }
    if han && !has_vietnamese_mark(meaning) {
        Language::Chinese
    } else {
        Language::Vietnamese
    }
}

/// Han next to kana is Japanese, next to Hangul Korean, alone Mandarin.
fn resolve_cjk(pieces: &mut [Piece<'_>], words: &[usize]) {
    let families: Vec<Option<Family>> = pieces.iter().map(|piece| piece.family).collect();
    let cjk = |index: usize| {
        matches!(
            families[index],
            Some(Family::Han | Family::Kana | Family::Hangul)
        )
    };
    for run in words.chunk_by(|a, b| cjk(*a) && cjk(*b)) {
        let has = |wanted| run.iter().any(|index| families[*index] == Some(wanted));
        let language = if has(Family::Kana) {
            Language::Japanese
        } else if has(Family::Hangul) {
            Language::Korean
        } else {
            Language::Chinese
        };
        for index in run {
            if families[*index] == Some(Family::Han) {
                pieces[*index].language = Some(language);
            }
        }
    }
}

/// Unknown words take the language of the nearer sure word of their run. At
/// equal distance they follow the one after them, as "but no way" shows.
fn inherit(pieces: &mut [Piece<'_>], run: &[usize]) {
    let sure: Vec<Option<Language>> = run.iter().map(|index| pieces[*index].language).collect();
    for (at, index) in run.iter().enumerate() {
        if sure[at].is_some() {
            continue;
        }
        let before = (0..at)
            .rev()
            .find_map(|i| sure[i].map(|language| (at - i, language)));
        let after = (at + 1..run.len()).find_map(|i| sure[i].map(|language| (i - at, language)));
        pieces[*index].language = match (before, after) {
            // A word that cannot be Vietnamese goes to its English side.
            (Some((_, Language::English)), Some(_)) | (Some(_), Some((_, Language::English)))
                if pieces[*index].family == Some(Family::Latin)
                    && !could_be_vietnamese(pieces[*index].text) =>
            {
                Some(Language::English)
            }
            (Some((left, a)), Some((right, b))) => Some(if left < right { a } else { b }),
            (one, other) => one.or(other).map(|(_, language)| language),
        };
    }
}

/// Whether a word without marks has the shape of a Vietnamese syllable.
fn could_be_vietnamese(word: &str) -> bool {
    const ONSETS: &[&str] = &[
        "ngh", "ch", "gh", "gi", "kh", "ng", "nh", "ph", "qu", "th", "tr", "b", "c", "d", "g", "h",
        "k", "l", "m", "n", "p", "r", "s", "t", "v", "x", "",
    ];
    const RIMES: &[&str] = &[
        "a", "ac", "ach", "ai", "am", "an", "ang", "anh", "ao", "ap", "at", "au", "ay", "e", "ec",
        "ech", "em", "en", "eng", "enh", "eo", "ep", "et", "eu", "i", "ia", "ich", "iec", "iem",
        "ien", "ieng", "iep", "iet", "ieu", "im", "in", "inh", "ip", "it", "iu", "o", "oa", "oac",
        "oach", "oai", "oan", "oang", "oanh", "oat", "oay", "oc", "oe", "oen", "oet", "oi", "om",
        "on", "ong", "op", "ot", "u", "ua", "uan", "uang", "uat", "uay", "uc", "ue", "ui", "um",
        "un", "ung", "uo", "uoc", "uoi", "uom", "uon", "uong", "uop", "uot", "uou", "up", "ut",
        "uu", "uy", "uya", "uyen", "uyet", "uynh", "uyt", "y", "yem", "yen", "yet", "yeu",
    ];
    let lower = word.to_lowercase();
    ONSETS.iter().any(|onset| {
        lower
            .strip_prefix(onset)
            .is_some_and(|rime| RIMES.contains(&rime))
    })
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::Language::{Chinese, English, Japanese, Korean, Vietnamese};
    use super::*;

    static ROUTER: LazyLock<Router> = LazyLock::new(Router::default);

    fn dictionary() -> Dictionary {
        let entries = [
            ("a", "anh"),
            ("e", "em"),
            ("r", "rồi"),
            ("v", "vậy"),
            ("bt", "biết"),
            ("ko", "không"),
            ("ok", "ô kê"),
            ("mn", "mọi người"),
            (":)))", "mặt cười"),
            (":3", "mặt mèo"),
        ];
        Dictionary::new(entries).0
    }

    fn route(text: &str) -> Vec<(Language, String)> {
        let segments = ROUTER.route(text, &dictionary());
        segments
            .into_iter()
            .map(|segment| (segment.language, segment.text))
            .collect()
    }

    #[track_caller]
    fn check(text: &str, expected: &[(Language, &str)]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|(l, t)| (*l, (*t).to_owned()))
            .collect();
        assert_eq!(route(text), expected, "{text}");
    }

    #[test]
    fn languages_switch_inside_a_sentence() {
        check(
            "xin chào everyone, hôm nay こんにちは nhé",
            &[
                (Vietnamese, "xin chào"),
                (English, "everyone,"),
                (Vietnamese, "hôm nay"),
                (Japanese, "こんにちは"),
                (Vietnamese, "nhé"),
            ],
        );
        check(
            "안녕하세요 mọi người, 你好 nha",
            &[
                (Korean, "안녕하세요"),
                (Vietnamese, "mọi người,"),
                (Chinese, "你好"),
                (Vietnamese, "nha"),
            ],
        );
    }

    #[test]
    fn a_word_drawn_out_is_still_that_word() {
        check("koooo biếttttt", &[(Vietnamese, "không biết")]);
    }

    #[test]
    fn han_follows_the_script_beside_it() {
        check("今日は東京に行く", &[(Japanese, "今日は東京に行く")]);
        check("你好世界", &[(Chinese, "你好世界")]);
    }

    #[test]
    fn abbreviations_expand_only_in_vietnamese() {
        check(
            "I have a car nhưng a bt cái này",
            &[
                (English, "I have a car"),
                (Vietnamese, "nhưng anh biết cái này"),
            ],
        );
        check(
            "ok rồi, but ok lets go",
            &[(Vietnamese, "ô kê rồi,"), (English, "but ok lets go")],
        );
        check(
            "I have a car and press V",
            &[(English, "I have a car and press V")],
        );
        check("Mn ơi ko!", &[(Vietnamese, "Mọi người ơi không!")]);
    }

    #[test]
    fn owner_rewrites_do_not_leak_their_language() {
        check(
            "hello :)))",
            &[(English, "hello"), (Vietnamese, "mặt cười")],
        );
        check("ngủ ngon :3", &[(Vietnamese, "ngủ ngon mặt mèo")]);
    }

    #[test]
    fn ambiguous_words_follow_their_phrase() {
        check(
            "ăn no rồi but no way",
            &[(Vietnamese, "ăn no rồi"), (English, "but no way")],
        );
    }

    #[test]
    fn unaccented_vietnamese_is_not_taken_for_english() {
        for text in [
            "toi biet hom nay",
            "Loi nguyen",
            "Thai",
            "di an com",
            "dang lam gi do",
            "ngu chua",
            "me oi",
            "haha",
            "alo",
            "an com chua",
            "choi game di",
        ] {
            check(text, &[(Vietnamese, text)]);
        }
    }

    #[test]
    fn plain_english_is_english() {
        for text in [
            "good morning",
            "see you later",
            "server restarting",
            "what are you doing",
            "Don't worry",
        ] {
            check(text, &[(English, text)]);
        }
    }

    #[test]
    fn numbers_and_marks_stay_with_their_neighbours() {
        check("tôi có 3 con mèo", &[(Vietnamese, "tôi có 3 con mèo")]);
        check("I have 3 cats", &[(English, "I have 3 cats")]);
        check("2026", &[(Vietnamese, "2026")]);
        check(
            "tiê\u{0301}ng Viê\u{0323}t",
            // The same letters, composed.
            &[(Vietnamese, "tiếng Việt")],
        );
    }

    #[test]
    fn nothing_to_say_gives_no_segment() {
        assert!(route("").is_empty());
        assert!(route("... !!! ???").is_empty());
    }

    #[test]
    fn no_word_is_lost() {
        let text = "bt rồi hello bro, 你好 nhé, 今日は東京に行く, 안녕하세요 mọi người, but no way";
        let plain = Dictionary::default();
        let joined: String = ROUTER
            .route(text, &plain)
            .into_iter()
            .map(|s| s.text)
            .collect();
        let strip = |s: &str| s.split_whitespace().collect::<String>();
        assert_eq!(strip(&joined), strip(text));
    }

    #[test]
    fn decomposed_letters_read_like_composed_ones() {
        let router = Router::default();
        let (dictionary, _) = Dictionary::new([("bít", "biết")]);
        for text in ["tôi", "công ty", "lên game", "bít hông", "がんばって"] {
            let apart: String = text.nfd().collect();
            assert_eq!(
                router.route(&apart, &dictionary),
                router.route(text, &dictionary),
                "{text}"
            );
        }
    }
}
