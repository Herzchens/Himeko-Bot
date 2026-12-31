//! What the model is told about who Himeko is and how to behave.
//!
//! The words are in `instruction/`, one file for each part, and become part of
//! the program when it is built.

/// Answered instead of joining in.
pub const SILENT: &str = "[silent]";

/// Policy and persona. An answer that repeats this is thrown away.
pub const INTERNAL: &str = concat!(
    include_str!("instruction/intro.md"),
    include_str!("instruction/default/persona.md"),
    include_str!("instruction/identity.md"),
    include_str!("instruction/operation/common.md"),
    include_str!("instruction/operation/tools.md"),
    include_str!("instruction/safety.md"),
)
.trim_ascii_end();

/// How she talks as one of the group, unless `intelligence.chat_style` says it.
pub const CHAT_STYLE: &str = include_str!("instruction/default/natural.md").trim_ascii_end();

/// What she is told when nobody asked her.
pub fn unasked(natural: bool) -> String {
    if natural {
        format!(
            include_str!("instruction/group/natural.md"),
            silent = SILENT
        )
    } else {
        format!(
            include_str!("instruction/group/proactive.md"),
            silent = SILENT
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same hashes as when the words were still in the code, also where Git
    /// writes other line ends. Whoever changes a word on purpose changes them.
    #[test]
    fn the_words_are_the_same_as_before() {
        let hash = |text: &str| himeko_core::textutil::convert("sha256", text);
        for (text, expected) in [
            (
                INTERNAL,
                "610cef696fbafe50881a14a1931cd7fca8f092cb69120a03f74399e6f282cd4e",
            ),
            (
                CHAT_STYLE,
                "0c5ba0570f57c01acf8b3e312a07c165b7d125c95b12a9fb446620cb037d1f54",
            ),
            (
                &unasked(true),
                "0b4ad281f72960261fc202747078302068c8d69cdf18692e5f5195f5bb43fa8e",
            ),
            (
                &unasked(false),
                "2f7b0b89f223407f7dddb2faed9f2b169189ce2b9fa275e2cd4b5a6ba52e0b4c",
            ),
        ] {
            assert_eq!(hash(text), Some(Ok(expected.into())), "{text}");
        }
    }
}
