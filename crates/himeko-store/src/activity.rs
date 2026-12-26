//! Polls, votes, suggestions, giveaways and lobbies: a body of its own kind,
//! and who chose what.

use std::collections::BTreeSet;

use himeko_core::ballot::Ballots;
use himeko_core::settings::Locale;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Error, Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Poll,
    Vote,
    Suggestion,
    Giveaway,
    Lobby,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Poll,
        Self::Vote,
        Self::Suggestion,
        Self::Giveaway,
        Self::Lobby,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Poll => "poll",
            Self::Vote => "vote",
            Self::Suggestion => "suggestion",
            Self::Giveaway => "giveaway",
            Self::Lobby => "lobby",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewActivity {
    pub kind: Kind,
    pub server: u64,
    pub channel: u64,
    pub creator: u64,
    pub closes: Option<i64>,
    /// The language of whoever makes it.
    pub locale: Locale,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity<T> {
    pub id: u64,
    pub kind: Kind,
    pub server: u64,
    pub channel: u64,
    pub message: Option<u64>,
    pub creator: u64,
    pub body: T,
    pub open: bool,
    pub closes: Option<i64>,
    /// Missing in what was made before languages were stored.
    pub locale: Option<Locale>,
    pub choices: Ballots,
}

const COLUMNS: &str = "id, kind, server, channel, message, creator, body, open, closes, locale";

fn read<T: DeserializeOwned>(connection: &Connection, row: &Row<'_>) -> Result<Activity<T>> {
    let id = row.get(0)?;
    let kind: String = row.get(1)?;
    let kind = Kind::ALL.into_iter().find(|known| known.name() == kind);
    let body: String = row.get(6)?;
    let mut choices = Ballots::new();
    let mut query =
        connection.prepare_cached("SELECT user, choice FROM entry WHERE activity = ?1")?;
    let mut rows = query.query([id])?;
    while let Some(entry) = rows.next()? {
        choices
            .entry(entry.get(0)?)
            .or_default()
            .insert(entry.get(1)?);
    }
    Ok(Activity {
        id,
        kind: kind.ok_or_else(|| Error::Damaged("unknown kind of activity".into()))?,
        server: row.get(2)?,
        channel: row.get(3)?,
        message: row.get(4)?,
        creator: row.get(5)?,
        body: serde_json::from_str(&body)?,
        open: row.get(7)?,
        closes: row.get(8)?,
        locale: row
            .get::<_, Option<String>>(9)?
            .and_then(|code| Locale::from_code(&code)),
        choices,
    })
}

/// Numbers are shared between the kinds. Another kind's is unknown here, because
/// its body could not be read.
fn find<T: DeserializeOwned>(
    connection: &Connection,
    kind: Kind,
    id: u64,
) -> Result<Option<Activity<T>>> {
    let mut query = connection.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM activity WHERE id = ?1 AND kind = ?2"
    ))?;
    let mut rows = query.query(params![id, kind.name()])?;
    rows.next()?.map(|row| read(connection, row)).transpose()
}

impl Store {
    pub async fn start_activity<T: Serialize>(&self, new: NewActivity, body: &T) -> Result<u64> {
        let body = serde_json::to_string(body)?;
        self.write(move |tx| {
            tx.execute(
                "INSERT INTO activity (kind, server, channel, creator, body, closes, locale) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![new.kind.name(), new.server, new.channel, new.creator, body, new.closes, new.locale.code()],
            )?;
            Ok(tx.query_row("SELECT last_insert_rowid()", [], |row| row.get(0))?)
        })
        .await
    }

    pub async fn activity<T: DeserializeOwned + Send + 'static>(
        &self,
        kind: Kind,
        id: u64,
    ) -> Result<Option<Activity<T>>> {
        self.call(move |connection| find(connection, kind, id))
            .await
    }

    /// Reads, decides and writes in one step: two clicks at once are two
    /// decisions in a row, and the second sees what the first did. A refusal
    /// changes nothing. `None` means that there is no such activity.
    pub async fn change_activity<T, R, E>(
        &self,
        kind: Kind,
        id: u64,
        change: impl FnOnce(&mut Activity<T>) -> std::result::Result<R, E> + Send + 'static,
    ) -> Result<Option<std::result::Result<(R, Activity<T>), E>>>
    where
        T: DeserializeOwned + Serialize + Send + 'static,
        R: Send + 'static,
        E: Send + 'static,
    {
        self.write(move |tx| {
            let Some(mut activity) = find::<T>(tx, kind, id)? else {
                return Ok(None);
            };
            let before = activity.choices.clone();
            let result = match change(&mut activity) {
                Ok(result) => result,
                Err(refused) => return Ok(Some(Err(refused))),
            };
            tx.execute(
                "UPDATE activity SET message = ?2, body = ?3, open = ?4, closes = ?5, channel = ?6 WHERE id = ?1",
                params![
                    id,
                    activity.message,
                    serde_json::to_string(&activity.body)?,
                    activity.open,
                    activity.closes,
                    activity.channel
                ],
            )?;
            // Only the people whose choice changed are written.
            let users: BTreeSet<u64> = before.keys().chain(activity.choices.keys()).copied().collect();
            for user in users {
                let choice = activity.choices.get(&user);
                if before.get(&user) == choice {
                    continue;
                }
                tx.execute("DELETE FROM entry WHERE activity = ?1 AND user = ?2", params![id, user])?;
                for choice in choice.into_iter().flatten() {
                    tx.execute("INSERT INTO entry VALUES (?1, ?2, ?3)", params![id, user, choice])?;
                }
            }
            Ok(Some(Ok((result, activity))))
        })
        .await
    }

    /// Closes what was shown in messages that are gone now. Nothing is drawn or
    /// told. Returns how many there were.
    pub async fn drop_activities(&self, messages: Vec<u64>) -> Result<usize> {
        self.write(move |tx| {
            let mut dropped = 0;
            for message in messages {
                dropped += tx.execute(
                    "UPDATE activity SET open = 0 WHERE message = ?1 AND open = 1",
                    [message],
                )?;
            }
            Ok(dropped)
        })
        .await
    }

    /// What should have closed by now.
    pub async fn due_activities(&self, now: i64) -> Result<Vec<(u64, Kind)>> {
        self.call(move |connection| {
            let mut query = connection.prepare_cached(
                "SELECT id, kind FROM activity WHERE open = 1 AND closes IS NOT NULL AND closes <= ?1 ORDER BY closes LIMIT 50",
            )?;
            let found = query.query_map([now], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
            let mut due = Vec::new();
            for row in found {
                let (id, name) = row?;
                due.extend(Kind::ALL.into_iter().find(|kind| kind.name() == name).map(|kind| (id, kind)));
            }
            Ok(due)
        })
        .await
    }

    pub async fn next_close(&self) -> Result<Option<i64>> {
        self.call(|connection| {
            let query = "SELECT min(closes) FROM activity WHERE open = 1 AND closes IS NOT NULL";
            Ok(connection
                .query_row(query, [], |row| row.get(0))
                .optional()?
                .flatten())
        })
        .await
    }

    pub async fn open_activities(&self, server: u64, kind: Kind) -> Result<usize> {
        self.call(move |connection| {
            let query =
                "SELECT count(*) FROM activity WHERE server = ?1 AND kind = ?2 AND open = 1";
            Ok(connection.query_row(query, params![server, kind.name()], |row| row.get(0))?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use himeko_core::ballot::{self, Refused};

    use super::*;

    const POLL: NewActivity = NewActivity {
        kind: Kind::Poll,
        server: 1,
        channel: 2,
        creator: 3,
        closes: Some(100),
        locale: Locale::En,
    };

    #[tokio::test]
    async fn a_board_without_its_message_is_over() {
        let store = Store::in_memory().await.unwrap();
        let id = store.start_activity(POLL, &String::new()).await.unwrap();
        let place = |poll: &mut Activity<String>| {
            poll.message = Some(77);
            Ok::<_, ()>(())
        };
        store
            .change_activity(Kind::Poll, id, place)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(store.drop_activities(vec![76]).await.unwrap(), 0);
        assert_eq!(store.drop_activities(vec![76, 77]).await.unwrap(), 1);
        assert!(store.due_activities(1000).await.unwrap().is_empty());
        let poll: Activity<String> = store.activity(Kind::Poll, id).await.unwrap().unwrap();
        assert_eq!((poll.open, poll.locale), (false, Some(Locale::En)));
    }

    #[tokio::test]
    async fn votes_cast_at_once_are_all_counted_and_replaced() {
        let store = Store::in_memory().await.unwrap();
        let id = store
            .start_activity(POLL, &"Ăn gì?".to_owned())
            .await
            .unwrap();
        let vote = |user: u64, choice: u8| {
            store.change_activity(Kind::Poll, id, move |poll: &mut Activity<String>| {
                ballot::cast(&mut poll.choices, user, BTreeSet::from([choice]), 2, false)
            })
        };
        let (a, b, c) = tokio::join!(vote(10, 0), vote(11, 1), vote(10, 1));
        for result in [a, b, c] {
            result.unwrap().unwrap().unwrap();
        }
        assert_eq!(
            vote(12, 5).await.unwrap().unwrap().unwrap_err(),
            Refused::UnknownOption
        );
        let poll: Activity<String> = store.activity(Kind::Poll, id).await.unwrap().unwrap();
        assert_eq!(ballot::tally(&poll.choices, 2), [0, 2]);
        assert_eq!(
            (poll.body.as_str(), poll.message, poll.open),
            ("Ăn gì?", None, true)
        );
    }

    #[tokio::test]
    async fn closing_happens_once() {
        let store = Store::in_memory().await.unwrap();
        let id = store.start_activity(POLL, &()).await.unwrap();
        assert_eq!(store.next_close().await.unwrap(), Some(100));
        assert!(store.due_activities(99).await.unwrap().is_empty());
        assert_eq!(store.due_activities(100).await.unwrap(), [(id, Kind::Poll)]);
        let close = || {
            store.change_activity(Kind::Poll, id, |poll: &mut Activity<()>| {
                if !poll.open {
                    return Err("closed");
                }
                poll.open = false;
                Ok(())
            })
        };
        let (first, second) = tokio::join!(close(), close());
        assert!(first.unwrap().unwrap().is_ok() && second.unwrap().unwrap().is_err());
        assert!(store.due_activities(500).await.unwrap().is_empty());
        assert_eq!(store.next_close().await.unwrap(), None);
        assert!(
            store
                .activity::<()>(Kind::Poll, id + 1)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn the_number_of_another_kind_is_unknown() {
        let store = Store::in_memory().await.unwrap();
        let id = store
            .start_activity(POLL, &"Ăn gì?".to_owned())
            .await
            .unwrap();
        // A vote's body could not even be read from a poll.
        let changed = store
            .change_activity(Kind::Vote, id, |_: &mut Activity<u64>| Ok::<_, ()>(()))
            .await;
        assert!(changed.unwrap().is_none());
    }
}
