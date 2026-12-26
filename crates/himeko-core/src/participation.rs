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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Addressed,
    /// The conversation with her goes on.
    Follows,
    /// Unasked. She may also decide to stay silent.
    Joins,
}

/// Seconds in which an answer to her is taken as part of the conversation.
const CONVERSATION: i64 = 120;

pub fn reason(mode: Participation, signals: &Signals) -> Option<Reason> {
    if signals.addressed {
        return Some(Reason::Addressed);
    }
    if !signals.open_channel || mode == Participation::Explicit {
        return None;
    }
    let talking = signals
        .since_exchange
        .is_some_and(|seconds| seconds <= CONVERSATION);
    if signals.named || (talking && signals.question) {
        return Some(Reason::Follows);
    }
    let rested = |seconds: i64, messages: u32| {
        signals
            .since_interjection
            .is_none_or(|since| since >= seconds)
            && signals.messages_since >= messages
    };
    let joins = match mode {
        Participation::Explicit | Participation::Contextual => false,
        Participation::Proactive => signals.question && rested(1800, 5),
        Participation::Natural => (signals.question && rested(300, 3)) || rested(600, 10),
    };
    joins.then_some(Reason::Joins)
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
            since_interjection: Some(299),
            ..Signals::default()
        };
        assert_eq!(
            MODES.map(|mode| reason(mode, &signals).is_some()),
            [false; 4]
        );
        signals.since_interjection = Some(1800);
        signals.messages_since = 2;
        assert_eq!(
            MODES.map(|mode| reason(mode, &signals).is_some()),
            [false; 4]
        );
        signals.since_exchange = Some(100);
        assert_eq!(
            reason(Participation::Contextual, &signals),
            Some(Reason::Follows)
        );
    }
}
