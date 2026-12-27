//! Words drawn out for effect, such as `AGHHHHH` or `quáaaaa`.

use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

use super::dictionary::Dictionary;
use super::language::{is_english, is_vietnamese};

/// No Latin word has the same letter so often in a row.
const DRAWN_OUT: usize = 3;

/// Shortens letters written three times or more. The owner's words stay as
/// they are, and so do numbers.
pub fn shorten(text: &str, dictionary: &Dictionary) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let inside = first.is_alphanumeric();
        let end = rest
            .find(|c: char| c.is_alphanumeric() != inside)
            .unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        if inside && dictionary.word(part).is_none() {
            word(part, &mut out);
        } else {
            out.push_str(part);
        }
        rest = after;
    }
    out
}

fn word(word: &str, out: &mut String) {
    let letters: Vec<char> = word.chars().collect();
    let runs: Vec<&[char]> = letters.chunk_by(|a, b| base(*a) == base(*b)).collect();
    let drawn_out =
        |run: &[char]| run.len() >= DRAWN_OUT && run.iter().all(|c| c.script() == Script::Latin);
    // `AAA`, `III` and `www` are written like that.
    let sign = runs.len() == 1 && letters.len() == DRAWN_OUT;
    if sign || !runs.iter().any(|run| drawn_out(run)) {
        out.push_str(word);
        return;
    }
    let write = |double: bool| {
        let mut text = String::with_capacity(word.len());
        for (at, run) in runs.iter().enumerate() {
            if !drawn_out(run) {
                text.extend(*run);
                continue;
            }
            // In `quáaaa` the letter with the mark is the one that counts.
            let letter = run.iter().find(|c| !c.is_ascii()).unwrap_or(&run[0]);
            text.push(*letter);
            // English has `oo` and `ee` before another letter.
            if double && at + 1 < runs.len() && matches!(base(*letter), 'e' | 'o') {
                text.push(*letter);
            }
        }
        text
    };
    let once = write(false);
    if is_english(&once) || is_vietnamese(&once) {
        out.push_str(&once);
    } else {
        out.push_str(&write(true));
    }
}

/// The letter without its marks, in lower case.
fn base(c: char) -> char {
    let letter = c.nfd().next().unwrap_or(c);
    letter.to_lowercase().next().unwrap_or(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(cases: &[(&str, &str)]) {
        let (dictionary, _) = Dictionary::new([("hmmm", "đang nghĩ"), ("đc", "được")]);
        for (written, read) in cases {
            assert_eq!(shorten(written, &dictionary), *read, "{written}");
        }
    }

    #[test]
    fn drawn_out_words_are_read_once() {
        check(&[
            ("AGHHHHHHHHHHHHHHHHHHHHHHHHHHH", "AGH"),
            (
                "aghHHhh, đauuuu quáaaaa trờiiii ơiiii",
                "agh, đau quá trời ơi",
            ),
            ("Đẹeeeppp", "Đẹp"),
            ("đccccc", "đc"),
            ("aaaaaaa", "a"),
            ("yesssss, sooooo niceeee", "yes, so nice"),
        ]);
    }

    #[test]
    fn the_sound_of_a_word_stays() {
        // `col`, `god` and `slep` would be other words, `long` and `ơi` not.
        check(&[
            ("cooool goooood sleeeep", "cool good sleep"),
            ("looong ooooi heeeello", "long oi hello"),
        ]);
    }

    #[test]
    fn ordinary_writing_stays() {
        for text in [
            "1000000 đồng, 0999.888.777",
            "AAA III www zzz",
            "xoong coffee book hahaha",
            "ああああ 哈哈哈哈 ㅋㅋㅋㅋ",
            "hmmm... :))))",
        ] {
            check(&[(text, text)]);
        }
    }
}
