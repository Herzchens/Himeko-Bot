//! When Himeko answers. This never changes what she may do.

use crate::settings::Participation;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Signals {
    /// A mention, a reply to her, or a private chat.
    pub addressed: bool,
    /// Whether the server lets her speak up in this channel.
    pub open_channel: bool,
    /// Her name is in the text.
    pub named: bool,
    pub question: bool,
    /// Seconds since she last answered this person here.
    pub since_exchange: Option<i64>,
    /// Seconds since she last spoke up unasked here.
    pub since_interjection: Option<i64>,
    /// Messages by others since then.
    pub messages_since: u32,
    /// How often in a row she chose to say nothing.
    pub silences: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Addressed,
    /// The conversation with her goes on.
    Follows,
    /// Unasked, after so many seconds and if nobody writes on. She may also
    /// decide to stay silent.
    Joins(i64),
}

/// Seconds in which an answer to her is taken as part of the conversation.
const CONVERSATION: i64 = 120;
/// Seconds in which she counts as one of those who are talking.
const PRESENT: i64 = 300;
/// The least seconds between two of her messages, doubled by every silence.
const BREATH: i64 = 12;
/// Seconds without a new message, so that people can finish.
const SETTLE: i64 = 4;

pub fn reason(mode: Participation, signals: &Signals) -> Option<Reason> {
    if signals.addressed {
        return Some(Reason::Addressed);
    }
    if !signals.open_channel || mode == Participation::Explicit {
        return None;
    }
    if signals.named || (talking(signals) && signals.question) {
        return Some(Reason::Follows);
    }
    let rested = |seconds: i64, messages: u32| {
        signals
            .since_interjection
            .is_none_or(|since| since >= seconds)
            && signals.messages_since >= messages
    };
    match mode {
        Participation::Explicit | Participation::Contextual => None,
        Participation::Proactive => {
            (signals.question && rested(1800, 5)).then_some(Reason::Joins(SETTLE))
        }
        Participation::Natural => chats(signals).map(Reason::Joins),
    }
}

/// Like a member of the group: she stays while there is something to say, and
/// comes back when there is a question or a real conversation.
fn chats(signals: &Signals) -> Option<i64> {
    let present = signals.silences == 0
        && signals
            .since_interjection
            .is_some_and(|since| since <= PRESENT);
    if !(present || talking(signals) || signals.question || signals.messages_since >= 3) {
        return None;
    }
    let pause = BREATH << signals.silences.min(5);
    let left = signals
        .since_interjection
        .map_or(0, |since| (pause - since).max(0));
    // Whoever writes later asks again.
    (left <= 60).then_some(left.max(SETTLE))
}

fn talking(signals: &Signals) -> bool {
    signals
        .since_exchange
        .is_some_and(|seconds| seconds <= CONVERSATION)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [Participation; 4] = [
        Participation::Explicit,
        Participation::Contextual,
        Participation::Proactive,
        Participation::Natural,
    ];

    #[test]
    fn she_always_answers_when_addressed_and_never_speaks_up_elsewhere() {
        for mode in MODES {
            assert_eq!(
                reason(
                    mode,
                    &Signals {
                        addressed: true,
                        ..Signals::default()
                    }
                ),
                Some(Reason::Addressed)
            );
            let elsewhere = Signals {
                named: true,
                question: true,
                messages_since: 99,
                ..Signals::default()
            };
            assert_eq!(reason(mode, &elsewhere), None, "{mode:?}");
        }
    }

    #[test]
    fn each_mode_adds_something() {
        let open = Signals {
            open_channel: true,
            messages_since: 50,
            ..Signals::default()
        };
        let named = Signals {
            named: true,
            ..open
        };
        let question = Signals {
            question: true,
            ..open
        };
        assert_eq!(
            MODES.map(|mode| reason(mode, &named).is_some()),
            [false, true, true, true]
        );
        assert_eq!(
            MODES.map(|mode| reason(mode, &question).is_some()),
            [false, false, true, true]
        );
        assert_eq!(
            MODES.map(|mode| reason(mode, &open).is_some()),
            [false, false, false, true]
        );
    }

    #[test]
    fn she_does_not_interrupt_again_soon() {
        let mut signals = Signals {
            open_channel: true,
            question: true,
            messages_since: 50,
            since_interjection: Some(1799),
            ..Signals::default()
        };
        assert_eq!(reason(Participation::Proactive, &signals), None);
        signals.since_interjection = Some(1800);
        signals.messages_since = 2;
        assert_eq!(reason(Participation::Proactive, &signals), None);
        signals.since_exchange = Some(100);
        assert_eq!(
            reason(Participation::Contextual, &signals),
            Some(Reason::Follows)
        );
    }

    #[test]
    fn as_one_of_the_group_she_talks_on_and_takes_a_breath() {
        let wait = |signals: Signals| {
            reason(
                Participation::Natural,
                &Signals {
                    open_channel: true,
                    messages_since: 1,
                    ..signals
                },
            )
        };
        let after = |seconds, silences| Signals {
            since_interjection: Some(seconds),
            silences,
            ..Signals::default()
        };
        // She does not start with a single remark, but stays once she is in.
        assert_eq!(wait(Signals::default()), None);
        assert_eq!(wait(after(2, 0)), Some(Reason::Joins(10)));
        assert_eq!(wait(after(200, 0)), Some(Reason::Joins(SETTLE)));
        assert_eq!(wait(after(400, 0)), None);
        // Having nothing to say makes her quieter, and not for ever.
        let asked = |seconds, silences| Signals {
            question: true,
            ..after(seconds, silences)
        };
        assert_eq!(wait(after(20, 1)), None);
        assert_eq!(wait(asked(20, 1)), Some(Reason::Joins(SETTLE)));
        assert_eq!(wait(asked(20, 4)), None);
        assert_eq!(wait(asked(400, 9)), Some(Reason::Joins(SETTLE)));
    }
}
