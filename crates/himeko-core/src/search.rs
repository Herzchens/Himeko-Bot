//! Finding the few texts that have to do with a question, without a model.

use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lower case and without diacritics, because many people type without them.
pub fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c })
        .collect()
}

/// Words that say nothing about the subject.
const COMMON: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "is", "are", "and", "or", "for", "me", "my", "you",
    "it", "i", "what", "how", "la", "va", "cua", "cho", "co", "khong", "minh", "ban", "toi", "nay",
    "do", "thi", "ma", "voi", "duoc", "gi", "nao", "nhe", "di", "oi", "mot", "cac", "nhung",
    "himeko",
];

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty() && !COMMON.contains(word))
        .map(str::to_owned)
        .collect()
}

/// Indices of the texts that fit best, best first. Rare words count more, and
/// texts that share nothing with the question are left out.
pub fn rank<'a>(
    question: &str,
    texts: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<usize> {
    let asked: HashSet<String> = words(question).into_iter().collect();
    let texts: Vec<HashMap<String, u32>> = texts
        .into_iter()
        .map(|text| {
            let mut count = HashMap::new();
            for word in words(text) {
                *count.entry(word).or_default() += 1;
            }
            count
        })
        .collect();
    let mut found: Vec<(f64, usize)> = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        let length = f64::from(text.values().sum::<u32>()).max(1.0).sqrt();
        let score: f64 = asked
            .iter()
            .filter_map(|word| {
                let times = f64::from(*text.get(word)?);
                let having = texts.iter().filter(|text| text.contains_key(word)).count();
                #[expect(clippy::cast_precision_loss, reason = "small numbers")]
                let rarity = ((texts.len() as f64 + 1.0) / (having as f64)).ln();
                Some(rarity * times / (times + 1.0))
            })
            .sum();
        if score > 0.0 {
            found.push((score / length, index));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    found
        .into_iter()
        .take(limit)
        .map(|(_, index)| index)
        .collect()
}

/// Paragraphs, joined up to about `size` characters.
pub fn passages(text: &str, size: usize) -> Vec<String> {
    let mut passages: Vec<String> = Vec::new();
    for paragraph in text
        .split("\n\n")
        .flat_map(|part| crate::text::chunk::split(part, size, |_| 1))
    {
        match passages.last_mut() {
            Some(last) if last.chars().count() + paragraph.chars().count() < size => {
                last.push_str("\n\n");
                last.push_str(paragraph);
            }
            _ => passages.push(paragraph.to_owned()),
        }
    }
    passages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diacritics_do_not_matter() {
        assert_eq!(fold("Đường VỀ nhà ấy"), "duong ve nha ay");
        let texts = [
            "Chia người chơi thành các đội",
            "Hẹn giờ và múi giờ",
            "Quay số trúng thưởng",
        ];
        assert_eq!(rank("chia doi giup minh", texts, 5), [0]);
        assert_eq!(rank("mấy giờ rồi", texts, 5), [1]);
        assert!(rank("thời tiết", texts, 5).is_empty() && rank("", texts, 5).is_empty());
    }

    #[test]
    fn the_best_text_comes_first() {
        let texts = [
            "nội quy máy chủ",
            "nội quy kênh thoại: không hét",
            "kênh thoại",
        ];
        assert_eq!(rank("nội quy kênh thoại", texts, 2)[0], 1);
    }

    #[test]
    fn passages_keep_all_words() {
        let text = "một hai\n\nba bốn\n\n".repeat(30);
        let passages = passages(&text, 50);
        assert!(passages.iter().all(|passage| passage.chars().count() <= 50));
        let words = |text: &str| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(words(&passages.join(" ")), words(&text));
    }
}
