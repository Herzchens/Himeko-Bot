//! Vietnamese words for "I" and "you" that do not fit each other.
//!
//! Which pair she uses is up to the persona, unless the person asks for one
//! ("làm anh tao đi"). Otherwise this only notices what is wrong with every
//! persona: "anh" with "mình", or "anh tao" repeated in the person's words.

/// Only for answers that are talk. Stories and quotes have other speakers.
const LONGEST: usize = 700;

const KIN: &[&str] = &[
    "anh", "chị", "em", "bạn", "mẹ", "má", "bố", "ba", "ông", "bà", "vợ", "chồng", "con", "cô",
    "chú", "bác", "cậu", "dì", "nhà",
];

/// What the person calls themself when talking about somebody of theirs.
const THEIRS: &[&str] = &["tao", "tui", "t"];

/// What follows a word for "I" or "you" that does something.
const DOES: &[&str] = &[
    "là", "sẽ", "không", "cũng", "có", "nghĩ", "thấy", "đang", "đã", "vẫn", "rất", "biết", "hiểu",
    "chưa", "muốn", "xin", "thích", "chọn", "nghe", "sẵn", "cần", "chỉ", "hơi", "đây", "chào",
    "cảm", "luôn", "rồi", "vừa", "chẳng", "chả", "k", "ko", "làm", "giúp", "hứa", "gọi", "nói",
    "đi", "ở", "ăn", "đồng", "đợi", "nhớ", "tin", "bảo", "hỏi", "chúc",
];

/// The words for "I" and "you".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub own: &'static str,
    /// Unknown if she is "em" of somebody who did not say what they are.
    pub other: Option<&'static str>,
}

/// For her mother, whatever anybody asks for.
pub const MOTHER: Pair = Pair {
    own: "con",
    other: Some("mẹ"),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slip {
    /// Not the pair that was agreed on.
    Agreed(Pair),
    /// The words for "I" and "you" are of different pairs.
    Mixed,
    /// Somebody else's relative in that person's words.
    Repeated,
}

/// Lower-case words; an empty one stands for the end of a clause.
fn words(text: &str) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut word = String::new();
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            all.push(std::mem::take(&mut word));
        }
        if !c.is_whitespace() {
            all.push(String::new());
        }
    }
    all.push(word);
    all.push(String::new());
    all
}

fn is_for_herself(words: &[String], own: &str) -> bool {
    words
        .windows(2)
        .any(|pair| pair[0] == own && DOES.contains(&pair[1].as_str()))
}

/// Whether somebody is spoken to as `other`: "chào anh", "anh ơi", "anh nhé".
fn is_spoken_to(words: &[String], other: &str) -> bool {
    words.windows(3).any(|three| {
        let [before, word, after] = three else {
            return false;
        };
        let called = matches!(after.as_str(), "ơi" | "nhé" | "nha" | "ạ" | "nhỉ" | "à");
        let greeted = matches!(before.as_str(), "chào" | "chúc" | "ơn" | "giúp" | "trợ");
        // "chào anh ấy", "chào anh em", "chào anh Nam" may be about others.
        word == other && (called || greeted && (after.is_empty() || DOES.contains(&after.as_str())))
    })
}

/// "anh tao", but not "anh tạo" and not "anh, tao".
fn relative(words: &[String]) -> Option<(&str, &str)> {
    words.windows(2).find_map(|pair| {
        (KIN.contains(&pair[0].as_str()) && THEIRS.contains(&pair[1].as_str()))
            .then(|| (pair[0].as_str(), pair[1].as_str()))
    })
}

/// Words for the person who writes, and for the one they write to.
const ME: &[&str] = &["tao", "tui", "tôi", "toi", "mình", "minh", "tớ", "to", "t"];
const YOU: &[&str] = &[
    "mày", "may", "m", "bạn", "ban", "b", "cậu", "cau", "himeko", "bà", "ông", "you",
];

/// What may follow a wish: "làm anh tao đi", but not "làm anh tao buồn".
fn ends_a_wish(word: &str) -> bool {
    matches!(
        word,
        "" | "đi"
            | "di"
            | "nha"
            | "nhé"
            | "nhe"
            | "nhá"
            | "được"
            | "đc"
            | "dc"
            | "với"
            | "luôn"
            | "đê"
            | "nào"
            | "ko"
            | "không"
            | "k"
            | "hông"
            | "hong"
            | "himeko"
            | "nữa"
            | "thử"
            | "từ"
            | "và"
            | "cho"
            | "rồi"
            | "ok"
    )
}

fn kin(word: &str, ascii: bool) -> Option<&'static str> {
    match word {
        "anh" => Some("anh"),
        "chị" => Some("chị"),
        "chi" if ascii => Some("chị"),
        "em" => Some("em"),
        _ => None,
    }
}

/// She is one of the two; an older sister or brother says "em" to the person.
const fn with_own(own: &'static str, other: Option<&'static str>) -> Pair {
    let other = match (own.as_bytes(), other) {
        (b"em", other) => other,
        _ => Some("em"),
    };
    Pair { own, other }
}

/// How she answers somebody who is `other`. Among her own she is the eldest
/// sister, so "em" are younger than her.
fn with_other(other: &'static str) -> Pair {
    Pair {
        own: if other == "em" { "chị" } else { "em" },
        other: Some(other),
    }
}

/// What a message asks for: `Some(None)` is the usual way again.
fn wish(message: &str) -> Option<Option<Pair>> {
    const MORE: &[&str] = &[
        "trai", "gái", "gai", "hai", "ba", "cả", "ca", "lớn", "nuôi", "nuoi", "ruột", "út", "kết",
    ];
    const NOT: &[&str] = &[
        "đừng", "dung", "không", "khỏi", "khoi", "hết", "ngừng", "bỏ",
    ];
    const OTHERS: &[&str] = &[
        "nó", "no", "ai", "họ", "ấy", "hắn", "người", "thằng", "con", "là",
    ];
    let ascii = message.is_ascii();
    let words = words(message);
    let at = |index: usize| words.get(index).map_or("", String::as_str);
    let one_of = |list: &[&str], word: &str| list.contains(&word);
    let mut found = None;
    for index in 1..words.len() {
        let (before, word) = (at(index - 1), at(index));
        // "thế thôi làm em gái anh" is no refusal, "thôi làm anh nữa" is.
        let ends = (index..words.len().min(index + 7)).any(|near| at(near) == "nữa");
        let refused = (index.saturating_sub(3)..index)
            .rev()
            .take_while(|near| !at(*near).is_empty())
            .any(|near| one_of(NOT, at(near)) || ends && matches!(at(near), "thôi" | "thoi"));
        let wished = match word {
            "xưng" | "xung" => {
                let start = index + 1 + usize::from(matches!(at(index + 1), "hô" | "ho" | "là"));
                if matches!(at(start), "bình" | "binh") {
                    found = Some(None);
                    continue;
                }
                kin(at(start), ascii).map(|own| {
                    let called = (start + 1..words.len().min(start + 8)).find_map(|near| {
                        let calls = matches!(at(near), "gọi" | "goi" | "kêu" | "keu");
                        // "gọi anh", "gọi tao là anh"
                        calls
                            .then(|| (near + 1..near + 4).rev().find_map(|n| kin(at(n), ascii)))
                            .flatten()
                    });
                    with_own(own, called.or_else(|| kin(at(start + 1), ascii)))
                })
            }
            "gọi" | "goi" | "kêu" | "keu" => {
                let named = matches!(at(index + 2), "là" | "la" | "bằng" | "bang")
                    && (one_of(ME, at(index + 1)) || kin(at(index + 1), ascii).is_some());
                // "xưng em gọi anh" was understood above.
                let pair =
                    (1..=4).any(|back| index > back && matches!(at(index - back), "xưng" | "xung"));
                if pair {
                    None
                } else if named {
                    kin(at(index + 3), ascii)
                        .filter(|_| ends_a_wish(at(index + 4)))
                        .map(with_other)
                } else {
                    kin(at(index + 1), ascii)
                        .filter(|_| matches!(at(index + 2), "đi" | "nha" | "nhé" | "nhe"))
                        .map(with_other)
                }
            }
            "làm" | "lam" | "thành" | "là" | "la" => {
                let Some(kind) = kin(at(index + 1), ascii) else {
                    continue;
                };
                let mut next = index + 2;
                while one_of(MORE, at(next)) {
                    next += 1;
                }
                let of = matches!(at(next), "của" | "cua" | "cho");
                next += usize::from(of);
                let whose = at(next);
                let is = matches!(word, "là" | "la");
                if one_of(ME, before) {
                    // "tao là anh mày", "để tao làm anh nhé"
                    let yours = one_of(YOU, whose) && ends_a_wish(at(next + 1));
                    (yours || !is && ends_a_wish(whose)).then(|| with_other(kind))
                } else if one_of(OTHERS, before) || is && !one_of(YOU, before) {
                    None
                } else if one_of(ME, whose) && ends_a_wish(at(next + 1)) {
                    Some(with_own(kind, None))
                } else if let Some(person) = kin(whose, ascii)
                    && ends_a_wish(at(next + 1))
                    && (of || kind == "em")
                    && person != kind
                {
                    // "làm em gái anh nhé", "làm anh của em đi"
                    Some(with_own(kind, Some(person)))
                } else {
                    (!is && !whose.is_empty() && ends_a_wish(whose) || refused)
                        .then(|| with_own(kind, None))
                }
            }
            _ => None,
        };
        if let Some(pair) = wished {
            found = Some((!refused).then_some(pair));
        }
    }
    found
}

/// Whether a message is about how the two speak to each other.
pub fn is_wish(message: &str) -> bool {
    wish(message).is_some()
}

/// "em ơi" and "anh buồn quá" say it without asking for it.
fn called(message: &str) -> Option<Pair> {
    const ASKS: &[&str] = &[
        "à", "hả", "không", "ko", "k", "chưa", "thế", "vậy", "nhỉ", "gì", "sao", "đâu", "ai",
        "nào", "đi", "mấy",
    ];
    let ascii = message.is_ascii();
    let words = words(message);
    let hailed = words.windows(2).find_map(|two| {
        (matches!(two[1].as_str(), "ơi" | "iu") || ascii && two[1] == "oi")
            .then(|| kin(&two[0], ascii))
            .flatten()
            .map(|own| with_own(own, None))
    });
    hailed.or_else(|| {
        // "Anh Nam ốm rồi" is about somebody else, "anh ăn cơm chưa" asks her.
        let named = message
            .split_whitespace()
            .nth(1)
            .is_some_and(|word| word.starts_with(char::is_uppercase));
        let last = words.iter().rev().find(|word| !word.is_empty())?;
        let says = words.get(1).is_some_and(|word| word == "anh")
            && words.get(2).is_some_and(|next| {
                !THEIRS.contains(&next.as_str())
                    && !matches!(
                        next.as_str(),
                        "" | "ấy" | "ta" | "em" | "chị" | "là" | "của" | "trai" | "hai"
                    )
            });
        (says && !named && !message.contains('?') && !ASKS.contains(&last.as_str()))
            .then(|| with_other("anh"))
    })
}

/// What somebody calls themself who calls her "em".
fn calls_themself(message: &str) -> Option<&'static str> {
    words(message).windows(2).find_map(|two| {
        let others = THEIRS.contains(&two[1].as_str())
            || matches!(
                two[1].as_str(),
                "ấy" | "ta" | "em" | "chị" | "ơi" | "của" | "trai"
            );
        kin(&two[0], false).filter(|who| *who != "em" && !others)
    })
}

/// The pair that holds for a person, from their messages, the latest first.
///
/// `loosely` also takes how they call her, for personas without words of their
/// own.
pub fn agreed<'a>(
    messages: impl IntoIterator<Item = &'a str> + Clone,
    loosely: bool,
) -> Option<Pair> {
    // What was asked for counts more than how somebody happened to call her.
    let mut loose = None;
    let mut asked = None;
    for message in messages.clone() {
        asked = wish(message);
        if asked.is_some() {
            break;
        }
        if loosely && loose.is_none() {
            loose = called(message);
        }
    }
    let mut pair = asked.flatten().or(loose)?;
    if pair.other.is_none() {
        pair.other = messages.into_iter().find_map(calls_themself);
    }
    Some(pair)
}

/// Whether an earlier message asked for a pair, which answers above may show.
pub fn asked<'a>(messages: impl IntoIterator<Item = &'a str>) -> bool {
    messages
        .into_iter()
        .any(|message| matches!(wish(message), Some(Some(_))) || called(message).is_some())
}

/// A text for somebody else has words of its own.
fn asks_for_a_text(message: &str) -> bool {
    words(message).iter().any(|word| {
        matches!(
            word.as_str(),
            "viết"
                | "viet"
                | "dịch"
                | "dich"
                | "soạn"
                | "soan"
                | "thơ"
                | "kể"
                | "caption"
                | "status"
                | "stt"
                | "write"
                | "translate"
                | "văn"
                | "câu"
                | "nhắn"
                | "truyện"
        )
    })
}

/// What is wrong with the forms of address in an answer.
pub fn slip(message: &str, answer: &str, agreed: Option<Pair>) -> Option<Slip> {
    if answer.chars().count() > LONGEST
        || answer.contains(['`', '"', '“', '«'])
        || asks_for_a_text(message)
    {
        return None;
    }
    let words = words(answer);
    let acts = |own: &&str| is_for_herself(&words, own);
    let called = |other: &&str| is_spoken_to(&words, other);
    if let Some(pair) = agreed {
        let has = |wanted: &[&str]| words.iter().any(|word| wanted.contains(&word.as_str()));
        let wrong = ["mình", "tôi", "tớ"].iter().any(acts)
            || pair.other.is_some_and(|right| {
                ["bạn", "cậu", "anh", "chị", "em"]
                    .iter()
                    .filter(|other| **other != right)
                    .any(called)
            })
            || !has(&[pair.own, pair.other.unwrap_or(pair.own)])
                && has(&["mình", "tôi", "tớ", "bạn", "cậu"]);
        if wrong {
            return Some(Slip::Agreed(pair));
        }
    } else if ["mình", "tớ"].iter().any(acts)
        && ["anh", "chị", "em"]
            .iter()
            .any(|other| called(other) || acts(other))
    {
        return Some(Slip::Mixed);
    }
    relative(&words).map(|_| Slip::Repeated)
}

/// The answer with the right words, if nothing but "mình" and "bạn" is wrong
/// with it. Asking the model again would make the person wait.
pub fn corrected(message: &str, answer: &str, pair: Pair) -> Option<String> {
    let words = words(answer);
    // "một mình" and "bạn bè" are no forms of address.
    let others = words
        .windows(2)
        .any(|two| match (two[0].as_str(), two[1].as_str()) {
            (before, "mình") => matches!(
                before,
                "một" | "chính" | "tự" | "chúng" | "bọn" | "tụi" | "nhà" | "hai" | "người"
            ),
            ("bạn", after) => matches!(
                after,
                "bè" | "trai" | "gái" | "thân" | "học" | "đời" | "của" | "cùng" | "ấy"
            ),
            (before, "bạn") => {
                matches!(before, "các" | "người" | "những" | "một" | "hai" | "kết")
            }
            _ => false,
        });
    if others {
        return None;
    }
    let new = reworded(answer, pair);
    (new != answer && slip(message, &new, Some(pair)).is_none()).then_some(new)
}

/// How a couple speaks to each other, if nobody asked for something else.
pub const fn of_role(role: crate::settings::Role) -> Pair {
    match role {
        crate::settings::Role::Girlfriend => Pair {
            own: "em",
            other: Some("anh"),
        },
        crate::settings::Role::Boyfriend => Pair {
            own: "anh",
            other: Some("em"),
        },
    }
}

/// The pair in words for the model.
pub fn in_words(pair: Pair) -> String {
    let other = pair.other.map_or_else(
        || "call them by their name until they say whether they are \"anh\" or \"chị\"".to_owned(),
        |other| format!("the person \"{other}\""),
    );
    format!("in Vietnamese call yourself \"{}\" and {other}", pair.own)
}

/// A sentence of the bot itself, written with "mình" and "bạn", in the words of
/// the pair. Nothing that somebody else wrote may go through here.
pub fn reworded(text: &str, pair: Pair) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let new = match word.as_str() {
            "mình" | "Mình" => Some(pair.own),
            "bạn" | "Bạn" => pair.other,
            _ => None,
        };
        match new {
            Some(new) if word.starts_with(char::is_uppercase) => {
                let mut letters = new.chars();
                out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(letters.as_str());
            }
            Some(new) => out.push_str(new),
            None => out.push_str(word),
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// What to say next to a message, before she gets it wrong.
///
/// `elsewhere` says that the answers above may use other words, for others or
/// from before.
pub fn notes(message: &str, agreed: Option<Pair>, elsewhere: bool) -> Vec<String> {
    let mut notes = Vec::new();
    match agreed {
        Some(MOTHER) => notes.push(format!(
            "This is your mother: {}, also if your earlier answers did not.",
            in_words(MOTHER)
        )),
        Some(pair) => notes.push(format!(
            "This is how you two speak to each other: {}, also if your earlier answers did not. Only the words and the closeness change: you are still Himeko, and need not explain it. If they only ask for these words now, agree in a few words.",
            in_words(pair)
        )),
        None if elsewhere => notes.push("Call yourself and this person by the words that your persona gives, not by others from the answers above: those were for somebody else or hold no longer.".to_owned()),
        None => {}
    }
    if wish(message).is_none()
        && let Some((who, whose)) = relative(&words(message))
    {
        notes.push(format!("\"{who} {whose}\" is a relative or friend of the person who wrote this, not of yours. Never repeat \"{whose}\"; say it from your side."));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_word_is_corrected_without_asking_again() {
        let him = of_role(crate::settings::Role::Boyfriend);
        assert_eq!(
            corrected("em đói", "Bạn muốn ăn gì thế? Mình nghe đây.", him).as_deref(),
            Some("Em muốn ăn gì thế? Anh nghe đây.")
        );
        for answer in [
            // Right already, or about somebody else.
            "Em muốn ăn gì thế?",
            "Mình ở nhà một mình à?",
            "Bạn bè của bạn đâu?",
            "Tôi không biết bạn.",
        ] {
            assert_eq!(corrected("em đói", answer, him), None, "{answer}");
        }
    }

    #[test]
    fn words_of_different_pairs_are_noticed() {
        for answer in [
            "Chào anh, mình là Himeko, con của Herzchen. Có gì mình có thể hỗ trợ thì cứ nói nhé.",
            "Chị ơi, tớ không biết đâu.",
            "Cảm ơn em, mình rất vui.",
            "Mình quay lại như cũ nhé. Mình nghĩ vậy, em thấy thế nào?",
        ] {
            assert_eq!(slip("", answer, None), Some(Slip::Mixed), "{answer}");
        }
    }

    #[test]
    fn every_pair_of_a_persona_is_fine() {
        for answer in [
            "Chào bạn, mình là Himeko.",
            "Chào cậu, tớ là Himeko.",
            "Chào anh, em là Himeko ạ.",
            "Chào em, chị là Himeko.",
            "Chào em, tôi là Himeko.",
            "Tôi không thể đổi thành người khác được, cậu ạ.",
            "Chúc anh ngủ ngon nhé!",
            "Mình có chào anh ấy rồi.",
            "Mình sẽ chào anh em trong server.",
            "Anh tạo kênh giúp em nhé.",
            "Con mèo này là của bạn à?",
        ] {
            assert_eq!(slip("", answer, None), None, "{answer}");
        }
    }

    #[test]
    fn her_mother_is_called_mother() {
        for answer in [
            "Chào bạn :)",
            "Con là Himeko. Mình sẽ giúp mẹ.",
            "Mình vẫn là Himeko mà.",
            "Mẹ ơi, tôi không biết.",
            "Sao thế? Có chuyện gì làm bạn thấy chán à?",
        ] {
            let found = slip("", answer, Some(MOTHER));
            assert_eq!(found, Some(Slip::Agreed(MOTHER)), "{answer}");
        }
        for answer in [
            "Con chào mẹ!",
            "Dạ.",
            "Haha",
            "Mẹ với bạn thân cãi nhau à?",
            "Con heo có 4 chân.",
            "Con thấy mình sai rồi, mẹ ạ.",
        ] {
            assert_eq!(slip("", answer, Some(MOTHER)), None, "{answer}");
        }
    }

    #[test]
    fn relatives_of_others_are_not_hers() {
        let said = "Rất vui được biết anh là anh tao.";
        assert_eq!(slip("", said, None), Some(Slip::Repeated));
        assert_eq!(slip("", "Rất vui được gặp anh của bạn.", None), None);
        assert!(notes("chào anh tao đi", None, false)[0].contains("anh tao"));
        assert!(notes("anh tạo kênh đi", None, false).is_empty());
        assert!(notes("làm anh tao đi", None, false).is_empty());
        assert_eq!(notes("chào anh tao đi", Some(MOTHER), false).len(), 2);
    }

    #[test]
    fn other_speakers_are_left_alone() {
        for answer in [
            "Cậu ta nói: \"Chào anh, mình là Nam.\"".to_owned(),
            "Chào anh, mình là Nam. ".repeat(40),
        ] {
            assert_eq!(slip("", &answer, None), None);
        }
        let wanted = "viết giúp mẹ câu chúc gửi đồng nghiệp";
        assert_eq!(slip(wanted, "Chúc bạn ngủ ngon.", Some(MOTHER)), None);
    }

    fn pair(message: &str) -> Option<Option<(&'static str, &'static str)>> {
        wish(message).map(|pair| pair.map(|pair| (pair.own, pair.other.unwrap_or("?"))))
    }

    #[test]
    fn she_can_be_asked_to_be_a_brother_or_a_sister() {
        for (message, own, other) in [
            ("làm anh tao đi", "anh", "em"),
            ("lam anh tao di", "anh", "em"),
            ("Himeko làm anh trai của mình nhé", "anh", "em"),
            ("làm anh của em được không", "anh", "em"),
            ("từ giờ mày là anh tao", "anh", "em"),
            ("làm chị gái tui nha", "chị", "em"),
            ("lam chi tao di", "chị", "em"),
            ("làm em gái anh nhé", "em", "anh"),
            ("làm em của chị đi", "em", "chị"),
            ("làm em tao đi", "em", "?"),
            ("tao là anh mày", "em", "anh"),
            ("để tao làm anh nhé", "em", "anh"),
            ("tôi là em của bạn", "chị", "em"),
            ("xưng em gọi anh đi", "em", "anh"),
            ("xưng anh gọi tao là em nhé", "anh", "em"),
            ("xưng hô anh em đi", "anh", "em"),
            ("gọi tao là anh đi", "em", "anh"),
            ("gọi mình là chị nhé", "em", "chị"),
            ("gọi tôi là em", "chị", "em"),
            ("thôi, làm anh tao đi", "anh", "em"),
            ("thế thôi làm em gái anh", "em", "anh"),
        ] {
            assert_eq!(pair(message), Some(Some((own, other))), "{message}");
        }
    }

    #[test]
    fn what_only_sounds_like_it_changes_nothing() {
        for message in [
            "đây là anh tao, chào anh ấy đi",
            "nó là anh tao",
            "ai làm anh tao buồn",
            "mày làm anh tao buồn đấy",
            "làm em vui đi",
            "làm ảnh cho tao",
            "làm anh em với nhau",
            "gọi anh Nam vào đây",
            "anh là anh của nó nè, em là ai thế",
            "anh tao đẹp trai ko",
            "tao là ai",
            "em là gì của anh",
            "chào",
            "",
        ] {
            assert_eq!(pair(message), None, "{message}");
        }
    }

    #[test]
    fn a_wish_holds_until_another_one() {
        let pair = agreed(
            ["ăn cơm chưa", "làm anh tao đi", "gọi tao là anh đi"],
            false,
        );
        assert_eq!(pair, Some(with_own("anh", None)));
        for back in [
            "thôi đừng làm anh tao nữa",
            "xưng hô bình thường đi",
            "đừng gọi tao là em",
            "thôi khỏi làm anh",
            "thôi làm anh tao nữa",
        ] {
            assert_eq!(agreed([back, "làm anh tao đi"], false), None, "{back}");
        }
        assert_eq!(agreed(["chào"], false), None);
        assert!(asked(["chào", "làm anh tao đi"]) && !asked(["chào", "xưng hô bình thường"]));
        assert!(notes("chào", None, true)[0].contains("persona"));
    }

    #[test]
    fn what_was_agreed_on_is_kept() {
        let brother = agreed(["làm anh tao đi"], false);
        for wrong in [
            "Chào anh, mình là Himeko.",
            "Được thôi, mình sẽ làm anh của em.",
            "Được, mình làm anh của bạn.",
            "Chào bạn nhé.",
            "Chào anh nhé!",
        ] {
            let found = slip("", wrong, brother);
            assert!(matches!(found, Some(Slip::Agreed(_))), "{wrong}");
        }
        for right in [
            "Ừ, anh đây. Em ăn cơm chưa?",
            "Anh nghĩ em nên ngủ sớm.",
            "Haha.",
        ] {
            assert_eq!(slip("", right, brother), None, "{right}");
        }
        assert!(notes("ok", brother, true)[0].contains("\"anh\""));
    }

    #[test]
    fn calling_her_by_such_a_word_is_enough_without_a_persona() {
        let chat = ["nhớ em ghê", "nay anh mệt quá", "em ơi"];
        assert_eq!(agreed(chat, true), Some(with_own("em", Some("anh"))));
        assert_eq!(agreed(chat, false), None);
        assert_eq!(
            agreed(["chị ơi giúp em với"], true),
            Some(with_own("chị", None))
        );
        assert_eq!(
            agreed(["em ơi", "anh tao về rồi"], true),
            Some(with_own("em", None))
        );
        assert_eq!(agreed(["xưng hô bình thường đi", "em ơi"], true), None);
        assert_eq!(agreed(["bạn ơi", "mẹ ơi"], true), None);
        assert!(is_wish("gọi tao là em đi") && !is_wish("em ơi"));
        let one = |message| agreed([message], true);
        assert_eq!(one("anh buồn"), Some(with_other("anh")));
        assert_eq!(one("chi oi e hoi cai nay voi"), Some(with_own("chị", None)));
        for other in [
            "anh ăn cơm chưa",
            "anh giỏi thế",
            "anh tao ốm rồi",
            "anh Nam ốm rồi",
            "anh ấy ốm rồi",
            "anh",
        ] {
            assert_eq!(one(other), None, "{other}");
        }
        // Asked for earlier, it stays although the words could be read otherwise.
        let brother = agreed(
            ["anh thương ai nhất", "anh giỏi quá", "làm anh tao đi"],
            true,
        );
        assert_eq!(brother, Some(with_own("anh", None)));
    }

    #[test]
    fn sentences_of_the_bot_use_the_same_words() {
        let said = "Bạn xem lại rồi xác nhận giúp mình nhé, chỉ bạn thấy thôi.";
        assert_eq!(
            reworded(said, MOTHER),
            "Mẹ xem lại rồi xác nhận giúp con nhé, chỉ mẹ thấy thôi."
        );
        assert_eq!(
            reworded(said, with_own("anh", None)),
            "Em xem lại rồi xác nhận giúp anh nhé, chỉ em thấy thôi."
        );
        assert_eq!(
            reworded("Mình chào bạn.", with_own("em", None)),
            "Em chào bạn."
        );
        assert_eq!(reworded("Please confirm it.", MOTHER), "Please confirm it.");
    }
}
