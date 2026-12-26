//! Reading messages aloud in voice channels.

pub mod audio;
pub mod provider;
pub mod rooms;
pub mod session;

/// A text typed for Himeko, without a message around it.
pub fn plain(text: &str) -> String {
    use himeko_core::text::filter::{Source, speakable};
    speakable(&Source {
        content: text,
        ..Source::default()
    })
}
