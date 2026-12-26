//! Saying who wrote a message before it is read.

use crate::settings::Attribution;

/// Whom the listeners heard last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    pub user: u64,
    /// When their message ended, in seconds of any steady clock.
    pub ended: u64,
}

/// `last` is what was really played: messages that were skipped or cancelled
/// before a word was heard do not count.
pub fn names(mode: Attribution, silence: u32, last: Option<Heard>, user: u64, now: u64) -> bool {
    let changed = last.is_none_or(|last| last.user != user);
    match mode {
        Attribution::Disabled => false,
        Attribution::Always => true,
        Attribution::OnChange => changed,
        Attribution::Smart => {
            changed || last.is_some_and(|last| now.saturating_sub(last.ended) >= u64::from(silence))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_said_when_it_helps() {
        let last = Some(Heard {
            user: 1,
            ended: 100,
        });
        for (mode, same, later, other) in [
            (Attribution::Disabled, false, false, false),
            (Attribution::Always, true, true, true),
            (Attribution::OnChange, false, false, true),
            (Attribution::Smart, false, true, true),
        ] {
            assert_eq!(names(mode, 30, last, 1, 129), same, "{mode:?}");
            assert_eq!(names(mode, 30, last, 1, 130), later, "{mode:?}");
            assert_eq!(names(mode, 30, last, 2, 101), other, "{mode:?}");
            assert_eq!(names(mode, 30, None, 1, 0), mode != Attribution::Disabled);
        }
    }
}
