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
const OVERHEARD: usize = 12;
const LIFETIME: i64 = 1800;
const PLACES: usize = 500;

#[derive(Default)]
struct Place {
    exchanges: VecDeque<Exchange>,
    overheard: VecDeque<Overheard>,
    interjected: Option<i64>,
    messages_since: u32,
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

    /// Only for channels where Himeko may speak up.
    pub fn overhear(&self, channel: u64, heard: Overheard) {
        self.with(Audience::Channel(channel), heard.at, |place| {
            if place.overheard.len() >= OVERHEARD {
                place.overheard.pop_front();
            }
            place.overheard.push_back(heard);
            place.messages_since = place.messages_since.saturating_add(1);
        });
    }

    pub fn overheard(&self, channel: u64, now: i64) -> Vec<Overheard> {
        self.with(Audience::Channel(channel), now, |place| {
            place.overheard.iter().cloned().collect()
        })
    }

    pub fn interjected(&self, channel: u64, now: i64) {
        self.with(Audience::Channel(channel), now, |place| {
            place.interjected = Some(now);
            place.messages_since = 0;
        });
    }

    /// Seconds since the last exchange with this person and since the last
    /// time Himeko spoke up, and the messages since then.
    pub fn since(&self, channel: u64, user: u64, now: i64) -> (Option<i64>, Option<i64>, u32) {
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
        memory.interjected(1, 20);
        memory.overhear(
            1,
            Overheard {
                user: 2,
                name: "B".into(),
                text: "x".into(),
                at: 25,
            },
        );
        assert_eq!(memory.since(1, 1, 30), (Some(20), Some(10), 1));
        assert_eq!(memory.since(1, 2, 30), (None, Some(10), 1));
    }
}
