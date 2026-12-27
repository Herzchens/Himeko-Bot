//! Turning a chat message into something worth saying aloud.
//!
//! 1. [`filter`] replaces what cannot be read (links, code, mentions, emoji).
//! 2. [`dictionary`] holds the owner's abbreviations.
//! 3. [`language`] splits the text by language and expands abbreviations only
//!    where the surrounding text is Vietnamese.
//! 4. [`chunk`] cuts each part to what a speech service accepts.

pub mod chunk;
pub mod dictionary;
pub mod filter;
pub mod language;
mod number;
mod stretch;

use unicode_segmentation::UnicodeSegmentation;

/// Characters as a reader counts them.
pub fn graphemes(text: &str) -> usize {
    text.graphemes(true).count()
}

pub fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
