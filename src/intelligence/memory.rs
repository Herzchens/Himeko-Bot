//! What was just talked about, in memory only and for a short time.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::config::Data;

/// Who can see a conversation. Conversations with different audiences never
/// mix, so nothing private shows up in public.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Audience {
    Channel(u64),
    /// Answers in a channel that only one person sees.
    Person(u64, u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub user: u64,
    pub name: String,
    pub question: String,
    pub answer: String,
    /// What the answer may be based on.
    pub data: BTreeSet<Data>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overheard {
    pub user: u64,
    pub name: String,
    pub text: String,
    pub at: i64,
}

const EXCHANGES: usize = 8;
const OVERHEARD: usize = 20;
const LIFETIME: i64 = 1800;
const PLACES: usize = 500;
/// Seconds after which she speaks even if people keep writing.
const IMPATIENCE: i64 = 20;
/// Seconds after which an unfinished attempt to speak up no longer counts.
const ATTEMPT: i64 = 90;

#[derive(Default)]
struct Place {
    exchanges: VecDeque<Exchange>,
    overheard: VecDeque<Overheard>,
    interjected: Option<i64>,
    messages_since: u32,
    silences: u32,
    /// Counts what was overheard.
    latest: u64,
    /// The first message she has not reacted to.
    waiting: Option<i64>,
    /// She is about to speak up since then.
    speaking: Option<i64>,
    touched: i64,
}

#[derive(Default)]
pub struct Memory(Mutex<HashMap<Audience, Place>>);

impl Memory {
    fn places(&self) -> MutexGuard<'_, HashMap<Audience, Place>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, audience: Audience, now: i64, act: impl FnOnce(&mut Place) -> T) -> T {
        let mut places = self.places();
        if places.len() >= PLACES && !places.contains_key(&audience) {
            places.retain(|_, place| now - place.touched < LIFETIME);
            if places.len() >= PLACES
                && let Some(oldest) = places
                    .iter()
                    .min_by_key(|(_, place)| place.touched)
                    .map(|(key, _)| *key)
            {
                places.remove(&oldest);
            }
        }
        let place = places.entry(audience).or_default();
        place.touched = now;
        place
            .exchanges
            .retain(|exchange| now - exchange.at < LIFETIME);
        place.overheard.retain(|heard| now - heard.at < LIFETIME);
        act(place)
    }

    pub fn remember(&self, audience: Audience, exchange: Exchange) {
        self.with(audience, exchange.at, |place| {
            if place.exchanges.len() >= EXCHANGES {
                place.exchanges.pop_front();
            }
            place.exchanges.push_back(exchange);
        });
    }

    pub fn recall(&self, audience: Audience, now: i64) -> Vec<Exchange> {
        self.with(audience, now, |place| {
            place.exchanges.iter().cloned().collect()
        })
    }

    /// Only for channels where Himeko may speak up. Returns the number of the
    /// message, for `take_the_floor`.
    pub fn overhear(&self, channel: u64, heard: Overheard) -> u64 {
        self.with(Audience::Channel(channel), heard.at, |place| {
            if place.overheard.len() >= OVERHEARD {
                place.overheard.pop_front();
            }
            place.waiting.get_or_insert(heard.at);
            place.overheard.push_back(heard);
            place.messages_since = place.messages_since.saturating_add(1);
            place.latest += 1;
            place.latest
        })
    }

    /// Whether she may speak up now because of a message: people finished
    /// writing, or do not stop, and she is not about to speak already.
    pub fn take_the_floor(&self, channel: u64, message: u64, now: i64) -> bool {
        self.with(Audience::Channel(channel), now, |place| {
            let settled = place.latest == message;
            let impatient = place.waiting.is_some_and(|since| now - since >= IMPATIENCE);
            let free = place.speaking.is_none_or(|since| now - since >= ATTEMPT);
            let may = place.waiting.is_some() && (settled || impatient) && free;
            if may {
                place.speaking = Some(now);
                place.waiting = None;
            }
            may
        })
    }

    /// What came of it, or of an answer in a channel where she may speak up.
    pub fn spoke(&self, channel: u64, said: Option<Overheard>, now: i64) {
        self.with(Audience::Channel(channel), now, |place| {
            place.speaking = None;
            place.interjected = Some(now);
            place.messages_since = 0;
            match said {
                Some(said) => {
                    place.silences = 0;
                    if place.overheard.len() >= OVERHEARD {
                        place.overheard.pop_front();
                    }
                    place.overheard.push_back(said);
                }
                None => place.silences = place.silences.saturating_add(1),
            }
        });
    }

    pub fn overheard(&self, channel: u64, now: i64) -> Vec<Overheard> {
        self.with(Audience::Channel(channel), now, |place| {
            place.overheard.iter().cloned().collect()
        })
    }

    /// Seconds since the last exchange with this person and since the last
    /// time Himeko spoke up, the messages since then, and how often in a row she
    /// had nothing to say.
    pub fn since(&self, channel: u64, user: u64, now: i64) -> (Option<i64>, Option<i64>, u32, u32) {
        self.with(Audience::Channel(channel), now, |place| {
            let exchange = place
                .exchanges
                .iter()
                .rev()
                .find(|exchange| exchange.user == user)
                .map(|exchange| now - exchange.at);
            (
                exchange,
                place.interjected.map(|at| now - at),
                place.messages_since,
                place.silences,
            )
        })
    }

    /// Everything one person said, everywhere.
    pub fn forget_user(&self, user: u64) {
        let mut places = self.places();
        places.retain(
            |audience, _| !matches!(audience, Audience::Person(_, owner) if *owner == user),
        );
        for place in places.values_mut() {
            place.exchanges.retain(|exchange| exchange.user != user);
            place.overheard.retain(|heard| heard.user != user);
        }
    }

    pub fn forget(&self, audience: Audience) {
        self.places().remove(&audience);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(user: u64, question: &str, at: i64) -> Exchange {
        Exchange {
            user,
            name: "A".into(),
            question: question.into(),
            answer: "ừ".into(),
            data: BTreeSet::new(),
            at,
        }
    }

    #[test]
    fn audiences_never_mix() {
        let memory = Memory::default();
        memory.remember(Audience::Person(5, 1), exchange(1, "bí mật", 0));
        for other in [
            Audience::Channel(5),
            Audience::Person(5, 2),
            Audience::Person(6, 1),
        ] {
            assert!(memory.recall(other, 0).is_empty());
        }
        assert_eq!(memory.recall(Audience::Person(5, 1), 0).len(), 1);
    }

    #[test]
    fn memory_is_short_and_bounded() {
        let memory = Memory::default();
        for at in 0..20 {
            memory.remember(Audience::Channel(1), exchange(1, &at.to_string(), at));
        }
        let kept = memory.recall(Audience::Channel(1), 20);
        assert_eq!((kept.len(), kept[0].question.as_str()), (EXCHANGES, "12"));
        assert!(
            memory
                .recall(Audience::Channel(1), 20 + LIFETIME)
                .is_empty()
        );
        for channel in 0..2000 {
            memory.remember(Audience::Channel(channel), exchange(1, "x", 0));
        }
        assert!(memory.places().len() <= PLACES);
    }

    #[test]
    fn somebody_can_be_forgotten() {
        let memory = Memory::default();
        memory.remember(Audience::Channel(1), exchange(1, "a", 0));
        memory.remember(Audience::Channel(1), exchange(2, "b", 0));
        memory.remember(Audience::Person(1, 1), exchange(1, "c", 0));
        memory.overhear(
            1,
            Overheard {
                user: 1,
                name: "A".into(),
                text: "d".into(),
                at: 0,
            },
        );
        memory.forget_user(1);
        assert_eq!(
            memory.recall(Audience::Channel(1), 0),
            [exchange(2, "b", 0)]
        );
        assert!(
            memory.recall(Audience::Person(1, 1), 0).is_empty()
                && memory.overheard(1, 0).is_empty()
        );
    }

    #[test]
    fn the_time_since_the_last_words_is_known() {
        let memory = Memory::default();
        memory.remember(Audience::Channel(1), exchange(1, "a", 10));
        memory.spoke(1, None, 20);
        memory.overhear(
            1,
            Overheard {
                user: 2,
                name: "B".into(),
                text: "x".into(),
                at: 25,
            },
        );
        assert_eq!(memory.since(1, 1, 30), (Some(20), Some(10), 1, 1));
        assert_eq!(memory.since(1, 2, 30), (None, Some(10), 1, 1));
    }

    #[test]
    fn she_speaks_once_and_after_people_have_finished() {
        let memory = Memory::default();
        let hear = |at| {
            memory.overhear(
                1,
                Overheard {
                    user: 2,
                    name: "B".into(),
                    text: "x".into(),
                    at,
                },
            )
        };
        let (first, second) = (hear(0), hear(2));
        assert!(!memory.take_the_floor(1, first, 4), "somebody wrote on");
        assert!(memory.take_the_floor(1, second, 6));
        let third = hear(7);
        assert!(!memory.take_the_floor(1, third, 11), "she is speaking");
        memory.spoke(1, None, 12);
        assert!(memory.take_the_floor(1, third, 13));
        memory.spoke(1, None, 14);
        assert!(!memory.take_the_floor(1, third, 15), "nothing new");
        // People who never stop do not keep her out.
        let fourth = hear(20);
        hear(39);
        assert!(memory.take_the_floor(1, fourth, 40));
        // An attempt that got lost does not either.
        let last = hear(41);
        assert!(memory.take_the_floor(1, last, 40 + ATTEMPT));
    }
}
