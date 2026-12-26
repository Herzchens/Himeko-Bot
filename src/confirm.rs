//! Asking before something that cannot be undone, or that the model proposed.
//!
//! What is confirmed is one command with fixed arguments. It works once, for a
//! short time, and only for the person who asked. Clicking runs the command as
//! if they had typed it now, so every permission is checked again.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::call::Args;

pub const LIFETIME: Duration = Duration::from_secs(120);
const LIMIT: usize = 1000;

pub struct Pending {
    pub user: u64,
    pub server: Option<u64>,
    pub channel: u64,
    pub path: &'static str,
    pub args: Args,
    made: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Unknown or too old.
    Gone,
    /// Only for a short time after it worked.
    Used,
    NotYours,
}

#[derive(Default)]
pub struct Confirmations(Mutex<HashMap<u128, Pending>>, Mutex<HashMap<u128, Instant>>);

impl Confirmations {
    pub fn ask(
        &self,
        user: u64,
        server: Option<u64>,
        channel: u64,
        path: &'static str,
        args: Args,
    ) -> u128 {
        let made = Instant::now();
        let key = rand::random();
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|_, old| made.duration_since(old.made) < LIFETIME);
        if waiting.len() >= LIMIT
            && let Some(oldest) = waiting
                .iter()
                .min_by_key(|(_, old)| old.made)
                .map(|(key, _)| *key)
        {
            waiting.remove(&oldest);
        }
        waiting.insert(
            key,
            Pending {
                user,
                server,
                channel,
                path,
                args,
                made,
            },
        );
        key
    }

    /// Takes it out, so that a second click finds nothing. A stranger's click
    /// changes nothing.
    pub fn take(
        &self,
        key: u128,
        user: u64,
        server: Option<u64>,
        channel: u64,
    ) -> Result<Pending, Refused> {
        self.take_at(key, user, server, channel, Instant::now())
    }

    fn take_at(
        &self,
        key: u128,
        user: u64,
        server: Option<u64>,
        channel: u64,
        now: Instant,
    ) -> Result<Pending, Refused> {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut used = self.1.lock().unwrap_or_else(PoisonError::into_inner);
        used.retain(|_, at| now.duration_since(*at) < LIFETIME);
        let Some(pending) = waiting.get(&key) else {
            return Err(if used.contains_key(&key) {
                Refused::Used
            } else {
                Refused::Gone
            });
        };
        if (pending.user, pending.server, pending.channel) != (user, server, channel) {
            return Err(Refused::NotYours);
        }
        let pending = waiting
            .remove(&key)
            .filter(|pending| now.duration_since(pending.made) < LIFETIME)
            .ok_or(Refused::Gone)?;
        used.insert(key, now);
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_confirmation_works_once_and_only_for_whoever_asked() {
        let waiting = Confirmations::default();
        let key = waiting.ask(1, Some(9), 5, "server leave", Args::new());
        for (user, server, channel) in [
            (2, Some(9), 5),
            (1, Some(8), 5),
            (1, None, 5),
            (1, Some(9), 6),
        ] {
            assert_eq!(
                waiting.take(key, user, server, channel).err(),
                Some(Refused::NotYours)
            );
        }
        assert_eq!(
            waiting.take(key, 1, Some(9), 5).unwrap().path,
            "server leave"
        );
        // A double click, not one that came too late.
        assert_eq!(waiting.take(key, 1, Some(9), 5).err(), Some(Refused::Used));
        assert_eq!(
            waiting.take(key ^ 1, 1, Some(9), 5).err(),
            Some(Refused::Gone)
        );
    }

    #[test]
    fn a_confirmation_expires() {
        let waiting = Confirmations::default();
        let key = waiting.ask(1, None, 5, "x", Args::new());
        assert_eq!(
            waiting
                .take_at(key, 1, None, 5, Instant::now() + LIFETIME)
                .err(),
            Some(Refused::Gone)
        );
    }

    #[test]
    fn asking_forever_stays_bounded() {
        let waiting = Confirmations::default();
        let keys: Vec<u128> = (0..1500)
            .map(|_| waiting.ask(1, None, 5, "x", Args::new()))
            .collect();
        assert_eq!(waiting.0.lock().unwrap().len(), LIMIT);
        assert!(waiting.take(keys[1499], 1, None, 5).is_ok());
    }
}
