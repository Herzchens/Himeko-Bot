//! What a model writes differently from people.

use unicode_segmentation::UnicodeSegmentation;

use crate::text::filter::{custom_emoji, is_emoji};

/// Changes everything but code.
fn in_prose(text: &str, mut change: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, block) in text.split("```").enumerate() {
        if at > 0 {
            out.push_str("```");
        }
        if at % 2 == 1 {
            out.push_str(block);
            continue;
        }
        for (at, part) in block.split('`').enumerate() {
            if at > 0 {
                out.push('`');
            }
            if at % 2 == 1 {
                out.push_str(part);
            } else {
                out.push_str(&change(part));
            }
        }
    }
    out
}

/// Writes a plain `-` for the long dashes that hardly anybody types.
pub fn plain_dashes(text: &str) -> String {
    in_prose(text, |prose| {
        let mut out = String::with_capacity(prose.len());
        let mut rest = prose.chars().peekable();
        while let Some(c) = rest.next() {
            match c {
                '—' | '―' => {
                    // "một—hai" are two halves of a sentence, not one word.
                    if out.ends_with(char::is_alphanumeric)
                        && rest.peek().is_some_and(|next| next.is_alphanumeric())
                    {
                        out.push_str(" - ");
                    } else {
                        out.push('-');
                    }
                }
                '–' => out.push('-'),
                _ => out.push(c),
            }
        }
        out
    })
}

/// A number in a box stands for the number.
fn is_decoration(cluster: &str) -> bool {
    is_emoji(cluster) && !cluster.starts_with(|c: char| c.is_ascii())
}

/// The pieces of a text, a custom emoji of Discord being one.
fn pieces(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let piece = rest.graphemes(true).next()?;
        let (used, emoji) = match custom_emoji(rest) {
            Some((used, _)) => (used, true),
            None => (piece.len(), is_decoration(piece)),
        };
        let (piece, after) = rest.split_at(used);
        rest = after;
        Some((piece, emoji))
    })
}

pub fn has_emoji(text: &str) -> bool {
    pieces(text).any(|(_, emoji)| emoji)
}

pub(crate) fn without_emoji(text: &str) -> String {
    pieces(text)
        .filter(|(_, emoji)| !emoji)
        .map(|(piece, _)| piece)
        .collect()
}

/// Keeps the first `most` emoji and takes the others out, with their space.
pub fn fewer_emoji(text: &str, most: usize) -> String {
    let left = take_emoji(text, most);
    if left.trim().is_empty() && !text.trim().is_empty() {
        // An emoji can be the whole answer.
        return take_emoji(text, 1);
    }
    left
}

fn take_emoji(text: &str, most: usize) -> String {
    let mut kept = 0;
    in_prose(text, |prose| {
        let mut out = String::with_capacity(prose.len());
        let mut dropped = false;
        for (cluster, emoji) in pieces(prose) {
            if emoji {
                if kept < most {
                    kept += 1;
                    dropped = false;
                    out.push_str(cluster);
                } else {
                    dropped = true;
                }
                continue;
            }
            if dropped {
                if cluster == " " && (out.is_empty() || out.ends_with([' ', '\n'])) {
                    continue;
                }
                if cluster.starts_with(['\n', '\r', '.', ',', '!', '?']) {
                    out.truncate(out.trim_end_matches(' ').len());
                }
                dropped = false;
            }
            out.push_str(cluster);
        }
        if dropped {
            out.truncate(out.trim_end_matches(' ').len());
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_dashes_become_plain_ones() {
        for (text, plain) in [
            (
                "Mình thích trà — nhất là trà sen.",
                "Mình thích trà - nhất là trà sen.",
            ),
            ("một—hai", "một - hai"),
            ("2020–2024", "2020-2024"),
            (
                "`a — b` — c\n```\nx — y\n```\n— hết",
                "`a — b` - c\n```\nx — y\n```\n- hết",
            ),
            ("không có gì", "không có gì"),
        ] {
            assert_eq!(plain_dashes(text), plain);
        }
    }

    #[test]
    fn only_so_many_emoji_stay() {
        for (text, most, left) in [
            ("Chào bạn! 🌸✨", 0, "Chào bạn!"),
            ("Chào bạn! 🌸✨", 1, "Chào bạn! 🌸"),
            (
                "🎉 Xong rồi 🎉.\nĐi thôi 🚗💨 nhé",
                0,
                "Xong rồi.\nĐi thôi nhé",
            ),
            ("🇻🇳 và 👨‍👩‍👧", 1, "🇻🇳 và"),
            ("1️⃣ Một 😀\n2️⃣ Hai", 0, "1️⃣ Một\n2️⃣ Hai"),
            ("Dùng `🌸` đi 🌸", 0, "Dùng `🌸` đi"),
            ("😂😂", 0, "😂"),
            ("Haha :)) ^^ <3", 0, "Haha :)) ^^ <3"),
            (
                "Ừ <:cheems_suyngam:1500138855809159340>. Vui <a:vay:1500138855809159341> nhé 😀",
                1,
                "Ừ <:cheems_suyngam:1500138855809159340>. Vui nhé",
            ),
        ] {
            assert_eq!(fewer_emoji(text, most), left, "{text}");
        }
        assert!(has_emoji("ừ <:cheems:1500138855809159340>") && !has_emoji("a <b:c> 12:30"));
        assert!(has_emoji("ừ 😀") && !has_emoji("ừ :) 1 # ©"));
    }
}
