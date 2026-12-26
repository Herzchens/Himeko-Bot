//! Cutting text to what one speech request accepts, at the best place there is.

use unicode_segmentation::UnicodeSegmentation;

/// Splits so that the summed `cost` of the characters of each part stays
/// within `limit`: after a sentence if possible, else after a clause, else
/// between words, else between graphemes. Nothing but spaces is dropped. A
/// single grapheme over the limit is a part of its own.
pub fn split(text: &str, limit: usize, cost: impl Fn(char) -> usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let cut = cut(rest, limit.max(1), &cost);
        let part = rest[..cut].trim_end();
        if !part.is_empty() {
            parts.push(part);
        }
        rest = rest[cut..].trim_start();
    }
    parts
}

fn cut(text: &str, limit: usize, cost: &impl Fn(char) -> usize) -> usize {
    let mut used = 0;
    let (mut sentence, mut clause, mut word) = (0, 0, 0);
    for (at, cluster) in text.grapheme_indices(true) {
        used += cluster.chars().map(cost).sum::<usize>();
        let end = at + cluster.len();
        if used > limit {
            // A sentence that ends early would leave a stub.
            let early = at / 3;
            return [sentence, clause, word]
                .into_iter()
                .find(|place| *place > early)
                .or_else(|| {
                    [sentence, clause, word]
                        .into_iter()
                        .find(|place| *place > 0)
                })
                .unwrap_or(if at == 0 { end } else { at });
        }
        let spaced = text[end..].chars().next().is_none_or(char::is_whitespace);
        match cluster {
            "." | "!" | "?" | "…" if spaced => sentence = end,
            "。" | "！" | "？" | "\n" => sentence = end,
            "," | ";" | ":" if spaced => clause = end,
            "，" | "、" | "；" => clause = end,
            _ if cluster.chars().all(char::is_whitespace) => word = end,
            _ => {}
        }
    }
    text.len()
}

/// Bytes of a character once escaped for SSML.
pub fn escaped_len(c: char) -> usize {
    match c {
        '&' => 5,
        '<' | '>' => 4,
        '"' | '\'' => 6,
        _ => c.len_utf8(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str, limit: usize) -> Vec<&str> {
        split(text, limit, |_| 1)
    }

    #[test]
    fn short_text_is_one_part_and_blank_text_is_none() {
        assert_eq!(chars(" chào bạn ", 100), ["chào bạn"]);
        assert!(chars("  \n ", 10).is_empty());
    }

    #[test]
    fn sentences_are_preferred_to_words() {
        assert_eq!(
            chars("Tôi về nhà. Hôm nay trời mưa", 20),
            ["Tôi về nhà.", "Hôm nay trời mưa"]
        );
        assert_eq!(chars("một hai, ba bốn năm", 12), ["một hai,", "ba bốn năm"]);
        assert_eq!(chars("3.14159 là số pi", 9), ["3.14159", "là số pi"]);
    }

    #[test]
    fn no_text_is_lost_and_no_part_is_too_long() {
        let text =
            "Đây là một câu khá dài, có dấu phẩy; và cảm thán! ".repeat(20) + &"x".repeat(250);
        for limit in [1, 7, 40, 100] {
            let parts = chars(&text, limit);
            assert!(parts.iter().all(|part| part.chars().count() <= limit));
            let strip = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(strip(&parts.concat()), strip(&text));
        }
    }

    #[test]
    fn a_grapheme_is_never_broken() {
        let family = "👨‍👩‍👧‍👦";
        assert_eq!(chars(&family.repeat(3), 7), [family; 3]);
        assert_eq!(chars(&family.repeat(2), 2), [family; 2]);
    }

    #[test]
    fn escaped_size_is_counted() {
        let parts = split("a&b&c&d", 12, escaped_len);
        assert_eq!(parts.concat(), "a&b&c&d");
        assert!(
            parts
                .iter()
                .all(|p| p.chars().map(escaped_len).sum::<usize>() <= 12)
        );
    }
}
