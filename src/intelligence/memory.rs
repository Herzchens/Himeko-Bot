//! What was just talked about, in memory only and for a short time.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::call::shorten;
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
    /// The others whose words it may be based on.
    pub people: BTreeSet<u64>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overheard {
    /// Discord's number of the message, or 0 for what she said.
    pub message: u64,
    pub user: u64,
    pub name: String,
    pub text: String,
    pub at: i64,
}

/// For each audience. How many go along with a question depends on their length.
const EXCHANGES: usize = 24;
/// Seconds after which an exchange is over. People come back to a talk after a
/// meal or a game.
const EXCHANGE_LIFETIME: i64 = 6 * 3600;
/// Characters that stay of a question and an answer once others followed.
const OLDER: (usize, usize) = (600, 1000);
const OVERHEARD: usize = 20;
/// The same for what was overheard.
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

/// When something had to be forgotten, so that an answer which was already on
/// its way does not bring it back.
#[derive(Default)]
struct Forgotten {
    latest: u64,
    /// Everything from before this counts as forgotten.
    floor: u64,
    users: HashMap<u64, u64>,
    places: HashMap<Audience, u64>,
}

impl Forgotten {
    const LIMIT: usize = 10_000;

    fn next(&mut self) -> u64 {
        self.latest += 1;
        if self.users.len() + self.places.len() >= Self::LIMIT {
            self.users.clear();
            self.places.clear();
            self.floor = self.latest;
        }
        self.latest
    }
}

#[derive(Default)]
pub struct Memory {
    places: Mutex<HashMap<Audience, Place>>,
    forgotten: Mutex<Forgotten>,
}

impl Memory {
    fn places(&self) -> MutexGuard<'_, HashMap<Audience, Place>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn forgotten(&self) -> MutexGuard<'_, Forgotten> {
        self.forgotten
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The present moment, for `remember`.
    pub fn moment(&self) -> u64 {
        self.forgotten().latest
    }

    fn with<T>(&self, audience: Audience, now: i64, act: impl FnOnce(&mut Place) -> T) -> T {
        let mut places = self.places();
        if places.len() >= PLACES && !places.contains_key(&audience) {
            places.retain(|_, place| now - place.touched < EXCHANGE_LIFETIME);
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
            .retain(|exchange| now - exchange.at < EXCHANGE_LIFETIME);
        place.overheard.retain(|heard| now - heard.at < LIFETIME);
        act(place)
    }

    /// `since` is the moment at which the question was asked. Whatever was to be
    /// forgotten in the meantime stays forgotten.
    pub fn remember(&self, audience: Audience, exchange: Exchange, since: u64) {
        // Held until it is stored, so that nothing is forgotten in between.
        let forgotten = self.forgotten();
        let later = |at: Option<&u64>| at.is_some_and(|at| *at > since);
        if forgotten.floor > since
            || later(forgotten.places.get(&audience))
            || later(forgotten.users.get(&exchange.user))
            || exchange
                .people
                .iter()
                .any(|user| later(forgotten.users.get(user)))
        {
            return;
        }
        self.with(audience, exchange.at, |place| {
            if place.exchanges.len() >= EXCHANGES {
                place.exchanges.pop_front();
            }
            if let Some(before) = place.exchanges.back_mut() {
                before.question = shorten(&before.question, OLDER.0);
                before.answer = shorten(&before.answer, OLDER.1);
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
    pub fn spoke(&self, channel: u64, said: Option<Overheard>, unasked: bool, now: i64) {
        self.with(Audience::Channel(channel), now, |place| {
            if unasked {
                place.speaking = None;
            } else {
                // Who waited for a pause sees that she has just said something.
                place.waiting = None;
            }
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

    /// Somebody deleted their message.
    pub fn unhear(&self, channel: u64, message: u64) {
        if let Some(place) = self.places().get_mut(&Audience::Channel(channel)) {
            place.overheard.retain(|heard| heard.message != message);
        }
    }

    /// Whether a message was neither deleted nor forgotten.
    pub fn still_heard(&self, channel: u64, message: u64) -> bool {
        self.places()
            .get(&Audience::Channel(channel))
            .is_some_and(|place| place.overheard.iter().any(|heard| heard.message == message))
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
        let mut forgotten = self.forgotten();
        let now = forgotten.next();
        forgotten.users.insert(user, now);
        let mut places = self.places();
        places.retain(
            |audience, _| !matches!(audience, Audience::Person(_, owner) if *owner == user),
        );
        for place in places.values_mut() {
            place
                .exchanges
                .retain(|exchange| exchange.user != user && !exchange.people.contains(&user));
            place.overheard.retain(|heard| heard.user != user);
        }
    }

    pub fn forget(&self, audience: Audience) {
        let mut forgotten = self.forgotten();
        let now = forgotten.next();
        forgotten.places.insert(audience, now);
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
            people: BTreeSet::new(),
            at,
        }
    }

    #[test]
    fn audiences_never_mix() {
        let memory = Memory::default();
        memory.remember(Audience::Person(5, 1), exchange(1, "bí mật", 0), 0);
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
        for at in 0..30 {
            memory.remember(Audience::Channel(1), exchange(1, &at.to_string(), at), 0);
        }
        let kept = memory.recall(Audience::Channel(1), 30);
        assert_eq!((kept.len(), kept[0].question.as_str()), (EXCHANGES, "6"));
        assert_eq!(
            memory.recall(Audience::Channel(1), 30 + 3600).len(),
            EXCHANGES,
            "an hour later the talk goes on"
        );
        assert!(
            memory
                .recall(Audience::Channel(1), 30 + EXCHANGE_LIFETIME)
                .is_empty()
        );
        for channel in 0..2000 {
            memory.remember(Audience::Channel(channel), exchange(1, "x", 0), 0);
        }
        assert!(memory.places().len() <= PLACES);
    }

    #[test]
    fn only_the_last_exchange_is_kept_in_full() {
        let memory = Memory::default();
        let long = "dài ".repeat(700);
        for at in 0..2 {
            memory.remember(Audience::Channel(1), exchange(1, &long, at), 0);
        }
        let kept = memory.recall(Audience::Channel(1), 2);
        assert!(kept[0].question.chars().count() <= OLDER.0 + 1);
        assert_eq!(kept[1].question, long);
    }

    #[test]
    fn somebody_can_be_forgotten() {
        let memory = Memory::default();
        memory.remember(Audience::Channel(1), exchange(1, "a", 0), 0);
        memory.remember(Audience::Channel(1), exchange(2, "b", 0), 0);
        memory.remember(Audience::Person(1, 1), exchange(1, "c", 0), 0);
        memory.overhear(
            1,
            Overheard {
                message: 7,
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
        memory.remember(Audience::Channel(1), exchange(1, "a", 10), 0);
        memory.spoke(1, None, true, 20);
        memory.overhear(
            1,
            Overheard {
                message: 7,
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
                    message: 7,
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
        memory.spoke(1, None, true, 12);
        assert!(memory.take_the_floor(1, third, 13));
        memory.spoke(1, None, true, 14);
        assert!(!memory.take_the_floor(1, third, 15), "nothing new");
        // People who never stop do not keep her out.
        let fourth = hear(20);
        hear(39);
        assert!(memory.take_the_floor(1, fourth, 40));
        // An attempt that got lost does not either.
        let last = hear(41);
        assert!(memory.take_the_floor(1, last, 40 + ATTEMPT));
    }

    #[test]
    fn an_answer_on_its_way_does_not_undo_forgetting() {
        let memory = Memory::default();
        let since = memory.moment();
        memory.forget_user(1);
        let mut about_one = exchange(2, "b", 0);
        about_one.people.insert(1);
        memory.remember(Audience::Channel(1), exchange(1, "a", 0), since);
        memory.remember(Audience::Channel(1), about_one.clone(), since);
        assert!(memory.recall(Audience::Channel(1), 0).is_empty());
        memory.remember(Audience::Channel(1), exchange(3, "c", 0), since);
        memory.remember(Audience::Channel(1), about_one, memory.moment());
        assert_eq!(memory.recall(Audience::Channel(1), 0).len(), 2);
        // What quotes them goes with them.
        memory.forget_user(1);
        assert_eq!(memory.recall(Audience::Channel(1), 0).len(), 1);
        let since = memory.moment();
        memory.forget(Audience::Channel(1));
        memory.remember(Audience::Channel(1), exchange(3, "c", 0), since);
        assert!(memory.recall(Audience::Channel(1), 0).is_empty());
    }

    #[test]
    fn an_answer_is_a_pause_but_not_the_end_of_her_own_turn() {
        let memory = Memory::default();
        let hear = |message, at| {
            memory.overhear(
                1,
                Overheard {
                    message,
                    user: 2,
                    name: "B".into(),
                    text: "x".into(),
                    at,
                },
            )
        };
        let first = hear(1, 0);
        memory.spoke(1, None, false, 2);
        assert!(!memory.take_the_floor(1, first, 4), "she just answered");
        let second = hear(2, 5);
        assert!(memory.take_the_floor(1, second, 9));
        let third = hear(3, 10);
        memory.spoke(1, None, false, 11);
        assert!(!memory.take_the_floor(1, third, 14));
        let fourth = hear(4, 15);
        assert!(!memory.take_the_floor(1, fourth, 19), "she still speaks");
        assert!(memory.still_heard(1, 4));
        memory.unhear(1, 4);
        assert!(!memory.still_heard(1, 4) && memory.still_heard(1, 3));
    }
}
