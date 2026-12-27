//! Small, exact operations on text.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256, Sha512};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub words: usize,
    /// What a reader sees as one character.
    pub graphemes: usize,
    pub characters: usize,
    pub lines: usize,
    pub bytes: usize,
}

pub fn count(text: &str) -> Counts {
    Counts {
        words: unicode_segmentation::UnicodeSegmentation::unicode_words(text).count(),
        graphemes: crate::text::graphemes(text),
        characters: text.chars().count(),
        lines: text.lines().count(),
        bytes: text.len(),
    }
}

/// Every operation that turns one text into another.
pub fn convert(operation: &str, text: &str) -> Option<Result<String, String>> {
    let decode = |bytes: Option<Vec<u8>>, what: &str| {
        bytes
            .ok_or_else(|| format!("not valid {what}"))
            .and_then(|bytes| {
                String::from_utf8(bytes).map_err(|_| "the result is not UTF-8 text".into())
            })
    };
    let json = |pretty| {
        serde_json::from_str::<serde::de::IgnoredAny>(text)
            .map(|_| lay_out(text, pretty))
            .map_err(|error| error.to_string())
    };
    Some(match operation {
        "upper" => Ok(text.to_uppercase()),
        "lower" => Ok(text.to_lowercase()),
        "title" => Ok(title(text)),
        "clean" => Ok(clean(text)),
        "nfc" => Ok(text.nfc().collect()),
        "nfd" => Ok(text.nfd().collect()),
        "nfkc" => Ok(text.nfkc().collect()),
        "nfkd" => Ok(text.nfkd().collect()),
        "codepoints" => Ok(text
            .chars()
            .map(|c| format!("U+{:04X}", u32::from(c)))
            .collect::<Vec<_>>()
            .join(" ")),
        "markdown_escape" => Ok(crate::greeting::escape(text)),
        "base64_encode" => Ok(STANDARD.encode(text)),
        "base64_decode" => {
            let compact: String = text.split_whitespace().collect();
            decode(
                [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
                    .iter()
                    .find_map(|engine| engine.decode(&compact).ok()),
                "Base64",
            )
        }
        "url_encode" => Ok(url_encode(text)),
        "url_decode" => decode(url_decode(text), "URL encoding"),
        "json_format" => json(true),
        "json_minify" => json(false),
        "sha256" => Ok(hex(&Sha256::digest(text))),
        "sha512" => Ok(hex(&Sha512::digest(text))),
        _ => return None,
    })
}

/// Only moves the space between the parts of valid JSON. Reading the values and
/// writing them again would round long numbers and drop repeated keys.
fn lay_out(json: &str, pretty: bool) -> String {
    let mut out = String::with_capacity(json.len());
    let mut depth = 0;
    let line = |out: &mut String, depth: usize| {
        if pretty {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    };
    let (mut quoted, mut escaped) = (false, false);
    for c in json.chars() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        if matches!(c, '}' | ']') {
            depth -= 1;
            if !out.ends_with(['{', '[']) {
                line(&mut out, depth);
            }
        } else if out.ends_with(['{', '[']) {
            line(&mut out, depth);
        }
        out.push(c);
        match c {
            '"' => quoted = true,
            '{' | '[' => depth += 1,
            ',' => line(&mut out, depth),
            ':' if pretty => out.push(' '),
            _ => {}
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for c in text.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = !(c.is_alphanumeric()
            || matches!(c, '\'' | '’')
            || unicode_normalization::char::is_combining_mark(c));
    }
    out
}

/// Single spaces, and at most one empty line in a row.
fn clean(text: &str) -> String {
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_owned()
}

fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digit = |byte: Option<u8>| {
                char::from(byte?)
                    .to_digit(16)
                    .and_then(|digit| u8::try_from(digit).ok())
            };
            out.push(digit(bytes.next())? * 16 + digit(bytes.next())?);
        } else {
            out.push(byte);
        }
    }
    Some(out)
}

/// The first place where two texts differ: line and character, from one.
pub fn difference(a: &str, b: &str) -> Option<(usize, usize)> {
    let (mut line, mut column) = (1, 1);
    let (mut left, mut right) = (a.chars(), b.chars());
    loop {
        match (left.next(), right.next()) {
            (None, None) => return None,
            (Some(x), Some(y)) if x == y => {
                if x == '\n' {
                    line += 1;
                    column = 1;
                } else {
                    column += 1;
                }
            }
            _ => return Some((line, column)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(operation: &str, text: &str) -> String {
        convert(operation, text).unwrap().unwrap()
    }

    #[test]
    fn counts_tell_characters_from_bytes() {
        assert_eq!(
            count("Xin chào 👨‍👩‍👧\nbạn"),
            Counts {
                words: 3,
                graphemes: 14,
                characters: 18,
                lines: 2,
                bytes: 34
            }
        );
        assert_eq!(
            count(""),
            Counts {
                words: 0,
                graphemes: 0,
                characters: 0,
                lines: 0,
                bytes: 0
            }
        );
    }

    #[test]
    fn every_encoding_comes_back() {
        for text in ["", "xin chào 100% & ?=/", "👨‍👩‍👧\n\t"] {
            assert_eq!(done("base64_decode", &done("base64_encode", text)), text);
            assert_eq!(done("url_decode", &done("url_encode", text)), text);
            assert_eq!(done("nfc", &done("nfd", text)), text);
        }
        assert_eq!(done("base64_decode", "fn4_"), done("base64_decode", "fn4/"));
    }

    #[test]
    fn known_values() {
        assert_eq!(
            done("sha256", "abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(done("sha512", "abc").starts_with("ddaf35a193617abacc417349ae204131"));
        assert_eq!(
            done("title", "nguyễn văn a’s nhà-to"),
            "Nguyễn Văn A’s Nhà-To"
        );
        assert_eq!(done("codepoints", "aộ"), "U+0061 U+1ED9");
        assert_eq!(done("clean", "  a   b \n\n\n\n c "), "a b\n\nc");
        assert_eq!(
            done("json_minify", "{ \"b\": 1, \"a\": [1, 2] }"),
            r#"{"b":1,"a":[1,2]}"#
        );
    }

    #[test]
    fn json_keeps_every_value() {
        let text = r#"{"id": 123456789012345678901234567890, "p": 1.10,
            "s": "a: {1, 2} \\\" ", "p": [], "o": { }, "l": [true, {"x": null}]}"#;
        assert_eq!(
            done("json_minify", text),
            r#"{"id":123456789012345678901234567890,"p":1.10,"s":"a: {1, 2} \\\" ","p":[],"o":{},"l":[true,{"x":null}]}"#
        );
        assert_eq!(
            done("json_format", text),
            r#"{
  "id": 123456789012345678901234567890,
  "p": 1.10,
  "s": "a: {1, 2} \\\" ",
  "p": [],
  "o": {},
  "l": [
    true,
    {
      "x": null
    }
  ]
}"#
        );
        assert_eq!(done("json_format", " 7 "), "7");
    }

    #[test]
    fn wrong_input_is_an_error() {
        for (operation, text) in [
            ("base64_decode", "@@@"),
            ("url_decode", "%G1"),
            ("url_decode", "%4"),
            ("url_decode", "%FF"),
            ("json_format", "{a:1}"),
        ] {
            assert!(convert(operation, text).unwrap().is_err(), "{operation}");
        }
        assert!(convert("eval", "1").is_none());
    }

    #[test]
    fn the_first_difference_is_found() {
        assert_eq!(difference("a\nbc", "a\nbd"), Some((2, 2)));
        assert_eq!(difference("ab", "abc"), Some((1, 3)));
        assert_eq!(difference("ab", "ab"), None);
    }
}
