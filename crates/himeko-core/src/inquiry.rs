//! When something has to be looked up. Models answer from memory and make up what
//! they do not know, so the bot looks it up before, and checks what they say
//! afterwards.

/// Around the name, and no part of it.
const AROUND: &[&str] = &[
    "nói", "kể", "tả", "chi", "tiết", "kỹ", "kĩ", "rõ", "hơn", "ra", "xem", "nghe", "coi", "cho",
    "biết", "về", "giới", "thiệu", "himeko", "ơi", "thế", "vậy", "à", "ừ", "ê", "này", "rồi",
    "giúp", "hộ", "giùm", "đi", "nào", "tra", "tìm", "hiểu", "thử", "hỏi", "ông", "bà", "và",
    "tao", "tôi", "mình", "em", "anh", "chị", "mẹ", "t",
];
/// Not somebody the web knows.
const HERE: &[&str] = &[
    "bạn", "mày", "m", "mi", "em", "anh", "chị", "mình", "tao", "t", "tôi", "tui", "tớ", "cậu",
    "nó", "họ", "mẹ", "con", "bố", "ba", "má", "cô", "chú", "đây", "kia", "đó", "đấy", "này",
    "himeko", "ai", "chủ", "người", "thằng", "đứa", "vợ", "chồng", "you", "he", "she", "they",
    "this", "that", "it", "i", "my", "your", "owner", "bot", "admin",
];

/// What to look up before a question is answered. `before` is what the same person
/// asked last.
pub fn to_look_up(question: &str, before: Option<&str>) -> Option<String> {
    about_somebody(question, before).or_else(|| changes_with_time(question))
}

/// Questions whose answer is another one than when the model was made.
fn changes_with_time(question: &str) -> Option<String> {
    const TOPICS: &[&[&str]] = &[
        &["mới", "nhất"],
        &["hiện", "nay"],
        &["hiện", "tại"],
        &["tỷ", "giá"],
        &["tỉ", "giá"],
        &["giá", "vàng"],
        &["giá", "xăng"],
        &["phiên", "bản"],
        &["tổng", "thống"],
        &["thủ", "tướng"],
        &["chủ", "tịch"],
        &["tổng", "bí", "thư"],
        &["vô", "địch"],
        &["tỉ", "số"],
        &["tỷ", "số"],
        &["thời", "tiết"],
        &["dân", "số"],
        &["ra", "mắt"],
        &["phát", "hành"],
        &["kỷ", "lục"],
        &["latest"],
        &["current"],
        &["president"],
        &["weather"],
    ];
    const ASKS: &[&str] = &[
        "nào", "gì", "ai", "mấy", "bao", "sao", "không", "chưa", "nhiêu", "nhất", "what", "who",
        "when", "which", "how",
    ];
    // About the people and things here, or what the bot has news of itself.
    const KNOWN: &[&str] = &[
        "bạn", "mày", "m", "himeko", "server", "sv", "kênh", "bot", "mẹ", "con", "nhà", "lớp",
        "code", "giftcode", "banner", "event", "viết", "dịch", "thơ", "truyện", "you", "your",
    ];
    let asked = words(question)?;
    let around = |word: &&String| AROUND.contains(&word.as_str());
    let core: Vec<&str> = asked
        .iter()
        .skip_while(around)
        .map(String::as_str)
        .collect();
    let about = TOPICS.iter().any(|topic| has(&asked, topic));
    let asks = question.contains('?') || core.iter().any(|word| ASKS.contains(word));
    let personal = core
        .iter()
        .any(|word| KNOWN.contains(word) || matches!(*word, "tao" | "mình" | "tôi" | "em" | "anh"));
    (about && asks && !personal && core.len() > 2).then(|| core.join(" "))
}

/// Dates, years and amounts in an answer that nothing in `known` says. `known` is
/// all that the model was given.
pub fn unfounded(question: &str, answer: &str, known: &str) -> Vec<String> {
    const MADE_UP_ON_PURPOSE: &[&str] = &[
        "viết", "thơ", "truyện", "dịch", "soạn", "caption", "write", "story", "poem", "tưởng",
        "ví", "code",
    ];
    let asked = question.to_lowercase();
    if answer.contains('`')
        || asked
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| MADE_UP_ON_PURPOSE.contains(&word))
    {
        return Vec::new();
    }
    let counts = question.chars().any(|c| c.is_ascii_digit());
    let said = known.to_lowercase();
    let known = numbers(known);
    let near = |wanted: &[u32]| {
        known.iter().enumerate().any(|(at, _)| {
            let part = &known[at..known.len().min(at + 4)];
            wanted.iter().all(|number| part.contains(number))
        })
    };
    let mut found = places(answer);
    found.retain(|place| !said.contains(&place.to_lowercase()));
    let tokens: Vec<&str> = answer.split_whitespace().collect();
    for (at, token) in tokens.iter().enumerate() {
        // Links and mentions come from elsewhere.
        if token.contains("://") || token.starts_with('<') {
            continue;
        }
        let token = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '%');
        let parts: Option<Vec<u32>> = token
            .split(['/', '-', '–'])
            .map(|part| part.parse().ok())
            .collect();
        let next = tokens.get(at + 1).map(|next| next.to_lowercase());
        let amount = token.ends_with('%')
            || next.is_some_and(|next| {
                let next = next.trim_matches(|c: char| !c.is_alphanumeric());
                matches!(
                    next,
                    "triệu" | "tỷ" | "tỉ" | "usd" | "đô" | "million" | "billion"
                )
            });
        let unknown = match parts.as_deref() {
            Some([year]) if (1000..=2100).contains(year) && token.len() == 4 => !near(&[*year]),
            Some(date)
                if date.len() > 1 && date.iter().any(|part| (1000..=2100).contains(part)) =>
            {
                !near(date)
            }
            _ if amount && !counts => numbers(token).iter().any(|number| !near(&[*number])),
            _ => false,
        };
        if unknown && found.len() < 8 && !found.iter().any(|one| one == token) {
            found.push(token.to_owned());
        }
    }
    found
}

/// An answer without the parts that say one of `claims`, if anything is left.
pub fn without(answer: &str, claims: &[String]) -> Option<String> {
    let says = |part: &str| claims.iter().any(|claim| part.contains(claim.as_str()));
    let mut left = String::with_capacity(answer.len());
    for line in answer.split_inclusive('\n') {
        // "1.5" and "ngày 1.1.2020" are no ends of sentences.
        for sentence in line.split_inclusive(". ") {
            if !says(sentence) {
                left.push_str(sentence);
                continue;
            }
            let mut kept: Vec<&str> = Vec::new();
            for (at, clause) in sentence.split(", ").enumerate() {
                if says(clause) {
                    if at == 0 {
                        break;
                    }
                } else {
                    kept.push(clause);
                }
            }
            if !kept.is_empty() {
                let mut kept = kept.join(", ");
                // The other half of the brackets went with what was cut.
                if kept.matches('(').count() > kept.matches(')').count()
                    && let Some(open) = kept.rfind('(')
                {
                    kept.truncate(open);
                }
                left.push_str(kept.trim_end_matches(['.', ' ', '\n']));
                left.push_str(if sentence.ends_with('\n') {
                    ".\n"
                } else {
                    ". "
                });
            }
        }
    }
    let left = left.trim().to_owned();
    // A few words are no answer any more.
    (left.split_whitespace().count() >= 5).then_some(left)
}

/// The names behind "quê ở", "tỉnh", "Đại học" and the like.
fn places(answer: &str) -> Vec<String> {
    const BEFORE: &[&str] = &[
        "quê ở",
        "quê tại",
        "quê quán",
        "quê gốc",
        "sinh ra ở",
        "sinh ra tại",
        "sinh tại",
        "tỉnh",
        "huyện",
        "xã",
        "đại học",
        "học viện",
    ];
    let mut found = Vec::new();
    for part in answer.split(['.', ',', ';', '\n', '(', ')', ':', '*']) {
        let words: Vec<&str> = part.split_whitespace().collect();
        for at in 1..words.len() {
            let before = words[..at].join(" ").to_lowercase();
            let named = BEFORE
                .iter()
                .any(|one| before == *one || before.ends_with(&format!(" {one}")));
            let capital = |word: &&&str| word.starts_with(char::is_uppercase);
            let name: Vec<&str> = words[at..].iter().take_while(capital).copied().collect();
            // "xã Hội" is no place, and one word alone says little.
            if named && name.len() > 1 {
                found.push(name.join(" "));
            }
        }
    }
    found
}

/// All numbers of a text in their order, with the months that have names.
fn numbers(text: &str) -> Vec<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| {
            word.parse().ok().or_else(|| {
                let start = word.get(..3)?;
                let at = MONTHS.iter().position(|month| *month == start)?;
                let full = word.len() == 3
                    || word.ends_with("ary")
                    || word.ends_with("ber")
                    || matches!(
                        word,
                        "march" | "april" | "june" | "july" | "august" | "sept"
                    );
                full.then(|| u32::try_from(at + 1).ok()).flatten()
            })
        })
        .collect()
}

/// `before` is what the same person asked last.
fn about_somebody(question: &str, before: Option<&str>) -> Option<String> {
    let asked = words(question)?;
    let more = has(&asked, &["chi", "tiết"])
        || has(&asked, &["tiểu", "sử"])
        || has(&asked, &["kỹ", "hơn"])
        || has(&asked, &["rõ", "hơn"]);
    // Official pages have that title; "là ai" mostly finds copied ones.
    let whose = |name: &str| format!("tiểu sử {name}");
    if let Some(name) = name(&asked) {
        return Some(whose(&name));
    }
    let details: &[&[&str]] = &[
        &["sinh", "năm"],
        &["sinh", "ngày"],
        &["bao", "nhiêu", "tuổi"],
        &["quê", "ở"],
        &["chức", "gì"],
        &["học", "trường"],
    ];
    let goes_on = asked.len() <= 8
        && (more || details.iter().any(|said| has(&asked, said)))
        && !asked
            .iter()
            .any(|word| matches!(word.as_str(), "bạn" | "mày" | "himeko"));
    if !goes_on {
        return None;
    }
    let name = name(&words(before?)?)?;
    Some(whose(&name))
}

/// Lower case. Nobody mentioned on Discord is looked up.
fn words(text: &str) -> Option<Vec<String>> {
    if text.contains('<') || text.chars().count() > 200 {
        return None;
    }
    Some(
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '\''))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

fn has(words: &[String], said: &[&str]) -> bool {
    at(words, said).is_some()
}

fn at(words: &[String], said: &[&str]) -> Option<usize> {
    words.windows(said.len()).position(|part| part == said)
}

fn name(words: &[String]) -> Option<String> {
    let before = |said: &[&str]| at(words, said).map(|end| &words[..end]);
    let after = |said: &[&str]| at(words, said).map(|start| &words[start + said.len()..]);
    let found = before(&["là", "ai"])
        .or_else(|| before(&["la", "ai"]))
        .filter(|name| !name.is_empty())
        .or_else(|| after(&["ai", "là"]))
        .or_else(|| after(&["tiểu", "sử"]))
        .or_else(|| after(&["who", "is"]))
        .or_else(|| after(&["who", "was"]))?;
    let around = |word: &&String| AROUND.contains(&word.as_str());
    let name: Vec<&str> = found
        .iter()
        .skip_while(around)
        .map(String::as_str)
        .collect();
    let end = name
        .iter()
        .rposition(|word| !AROUND.contains(word))
        .map_or(0, |last| last + 1);
    let name = &name[..end];
    if name.is_empty() || name.len() > 6 || HERE.contains(&name[0]) {
        return None;
    }
    Some(name.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somebody_known_is_looked_up() {
        for (question, before, wanted) in [
            ("Tô Lâm là ai", None, "tiểu sử tô lâm"),
            ("Nói chi tiết ra xem Tô Lâm là ai", None, "tiểu sử tô lâm"),
            ("ai là Sơn Tùng thế", None, "tiểu sử sơn tùng"),
            (
                "kể tiểu sử Võ Nguyên Giáp đi",
                None,
                "tiểu sử võ nguyên giáp",
            ),
            ("who is Ada Lovelace?", None, "tiểu sử ada lovelace"),
            (
                "nói chi tiết hơn đi",
                Some("Tô Lâm là ai"),
                "tiểu sử tô lâm",
            ),
            ("sinh năm bao nhiêu", Some("Tô Lâm là ai"), "tiểu sử tô lâm"),
        ] {
            assert_eq!(
                about_somebody(question, before).as_deref(),
                Some(wanted),
                "{question}"
            );
        }
    }

    #[test]
    fn what_changes_is_looked_up() {
        for question in [
            "giá vàng hôm nay bao nhiêu",
            "cho tao biết tổng thống Mỹ hiện tại là ai",
            "python phiên bản mới nhất là gì",
            "GTA 6 bao giờ ra mắt?",
        ] {
            assert!(to_look_up(question, None).is_some(), "{question}");
        }
        for question in [
            "phiên bản của bạn là gì",
            "hiện tại tao chán quá",
            "code genshin mới nhất là gì",
            "server hiện tại có bao nhiêu người",
            "viết bài về dân số đi",
            "mới nhất?",
        ] {
            assert_eq!(to_look_up(question, None), None, "{question}");
        }
    }

    #[test]
    fn what_nobody_said_is_cut_out() {
        let claims = ["Hưng Hà".to_owned(), "1975".to_owned()];
        assert_eq!(
            without(
                "Ông sinh ngày 10/7/1957, quê ở huyện Hưng Hà, là Giáo sư. Năm 1975, ông vào ngành. Ông là Tổng Bí thư.",
                &claims
            )
            .as_deref(),
            Some("Ông sinh ngày 10/7/1957, là Giáo sư. Ông là Tổng Bí thư.")
        );
        assert_eq!(
            without(
                "Ông là Tổng Bí thư của Đảng (sinh 1957, vào ngành 1975).",
                &claims
            )
            .as_deref(),
            Some("Ông là Tổng Bí thư của Đảng.")
        );
        assert_eq!(without("Ông sinh năm 1975.", &claims), None);
    }

    #[test]
    fn made_up_dates_are_noticed() {
        let known = "Time: Friday 2027-01-01\nTô Lâm (born July 10, 1957) ... 22/05/2024, 95 triệu, tỉnh Hưng Yên";
        for (answer, made_up) in [
            ("Ông sinh ngày 10/7/1957, nhậm chức 22-5-2024.", vec![]),
            ("Năm nay là 2027.", vec![]),
            (
                "Ông sinh 10/8/1957, vào ngành năm 1975.",
                vec!["10/8/1957", "1975"],
            ),
            ("Khoảng 30% dân số, tức 95 triệu.", vec!["30%"]),
            ("Ông quê tại Thái Bình.", vec!["Thái Bình"]),
            ("Ông quê ở tỉnh Hưng Yên, thích xã hội.", vec![]),
            (
                "Ông học tại trường Đại học Nội Vụ rồi đi làm.",
                vec!["Nội Vụ"],
            ),
            ("Xem <https://a.example/1999/12> nhé, số 1 luôn.", vec![]),
        ] {
            assert_eq!(unfounded("ai vậy", answer, known), made_up, "{answer}");
        }
        assert!(unfounded("viết truyện đi", "Năm 1820, ...", known).is_empty());
        assert!(unfounded("20 là mấy phần trăm của 50", "Là 40% nhé.", known).is_empty());
    }

    #[test]
    fn people_here_are_not() {
        for question in [
            "bạn là ai",
            "m là ai thế",
            "himeko là ai",
            "mẹ bạn là ai",
            "<@5011> là ai",
            "tao là ai",
            "nó là ai vậy",
            "chủ bot là ai",
            "nói chi tiết hơn đi",
            "hôm nay ăn gì",
        ] {
            assert_eq!(about_somebody(question, None), None, "{question}");
        }
        let before = Some("Tô Lâm là ai");
        assert_eq!(about_somebody("bạn sinh năm nào", before), None);
        assert_eq!(about_somebody("nói chi tiết hơn đi", Some("ăn gì")), None);
    }
}
