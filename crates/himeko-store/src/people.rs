//! Settings, penalties and usage. Settings are JSON documents, so that a new
//! one needs no migration.

use himeko_core::sanction::Record;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Result, Store};

/// What somebody asked and what came of it.
#[derive(Debug, Clone)]
pub struct Conversation {
    pub at: i64,
    pub user: u64,
    pub question: String,
    pub answer: String,
    /// `answer`, or why there was none.
    pub outcome: String,
}

/// Something a person asked Himeko to remember.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub id: i64,
    pub body: String,
    pub reason: Option<String>,
}

/// What one person used on one day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub requests: u32,
    /// The provider's own unit of cost.
    pub units: u64,
}

fn load<T: DeserializeOwned + Default>(connection: &Connection, query: &str, id: u64) -> Result<T> {
    let body: Option<String> = connection
        .query_row(query, [id], |row| row.get(0))
        .optional()?;
    body.map_or_else(|| Ok(T::default()), |body| Ok(serde_json::from_str(&body)?))
}

macro_rules! settings {
    ($read:ident, $change:ident, $table:literal, $column:literal) => {
        /// The defaults, if nothing was ever changed.
        pub async fn $read<T: DeserializeOwned + Default + Send + 'static>(
            &self,
            id: u64,
        ) -> Result<T> {
            self.call(move |connection| {
                load(
                    connection,
                    concat!("SELECT body FROM ", $table, " WHERE ", $column, " = ?1"),
                    id,
                )
            })
            .await
        }

        /// Changes them in one step, so that two changes at once both count.
        pub async fn $change<T: DeserializeOwned + Serialize + Default + Send + 'static>(
            &self,
            id: u64,
            change: impl FnOnce(&mut T) + Send + 'static,
        ) -> Result<T> {
            self.write(move |tx| {
                let mut settings: T = load(
                    tx,
                    concat!("SELECT body FROM ", $table, " WHERE ", $column, " = ?1"),
                    id,
                )?;
                change(&mut settings);
                let body = serde_json::to_string(&settings)?;
                tx.execute(
                    concat!("INSERT OR REPLACE INTO ", $table, " VALUES (?1, ?2)"),
                    params![id, body],
                )?;
                Ok(settings)
            })
            .await
        }
    };
}

impl Store {
    settings!(server_settings, change_server, "server_settings", "server");
    settings!(user_settings, change_user, "user_settings", "user");
    settings!(relation, change_relation, "relation", "user");

    pub async fn sanctions(&self) -> Result<Vec<(u64, Record)>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT user, offences, until FROM sanction")?;
            let found = query.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    Record {
                        offences: row.get(1)?,
                        until: row.get(2)?,
                    },
                ))
            })?;
            Ok(found.collect::<Result<_, _>>()?)
        })
        .await
    }

    pub async fn offend(&self, user: u64, now: i64, clean: i64) -> Result<Record> {
        self.write(move |tx| {
            let before = tx
                .query_row(
                    "SELECT offences, until FROM sanction WHERE user = ?1",
                    [user],
                    |row| {
                        Ok(Record {
                            offences: row.get(0)?,
                            until: row.get(1)?,
                        })
                    },
                )
                .optional()?
                .unwrap_or_default();
            let after = before.offend(now, clean);
            tx.execute(
                "INSERT OR REPLACE INTO sanction VALUES (?1, ?2, ?3)",
                params![user, after.offences, after.until],
            )?;
            Ok(after)
        })
        .await
    }

    pub async fn pardon(&self, user: u64) -> Result<bool> {
        self.write(move |tx| Ok(tx.execute("DELETE FROM sanction WHERE user = ?1", [user])? > 0))
            .await
    }

    /// `day` counts from the epoch.
    pub async fn usage(&self, day: i64, user: u64) -> Result<Usage> {
        self.call(move |connection| {
            let found = connection.query_row(
                "SELECT requests, units FROM usage WHERE day = ?1 AND user = ?2",
                params![day, user],
                |row| {
                    Ok(Usage {
                        requests: row.get(0)?,
                        units: row.get(1)?,
                    })
                },
            );
            Ok(found.optional()?.unwrap_or_default())
        })
        .await
    }

    pub async fn usage_of_all(&self, day: i64) -> Result<Usage> {
        self.call(move |connection| {
            Ok(connection.query_row(
                "SELECT coalesce(sum(requests), 0), coalesce(sum(units), 0) FROM usage WHERE day = ?1",
                [day],
                |row| Ok(Usage { requests: row.get(0)?, units: row.get(1)? }),
            )?)
        })
        .await
    }

    /// Adds to the day and forgets what is older than 31 days.
    pub async fn spend(&self, day: i64, user: u64, spent: Usage) -> Result<()> {
        self.write(move |tx| {
            tx.execute("DELETE FROM usage WHERE day < ?1", [day - 31])?;
            tx.execute(
                "INSERT INTO usage VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO UPDATE
                 SET requests = requests + excluded.requests, units = units + excluded.units",
                params![day, user, spent.requests, spent.units],
            )?;
            Ok(())
        })
        .await
    }

    /// The oldest first.
    pub async fn memories(&self, user: u64) -> Result<Vec<Memory>> {
        self.call(move |connection| {
            let mut found = connection.prepare_cached(
                "SELECT id, body, reason FROM memory WHERE user = ?1 ORDER BY id",
            )?;
            let rows = found.query_map([user], |row| {
                Ok(Memory {
                    id: row.get(0)?,
                    body: row.get(1)?,
                    reason: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    /// Nothing is added beyond `most`. The same text again only gets the new
    /// reason. Returns whether it is remembered.
    pub async fn remember(
        &self,
        user: u64,
        body: String,
        reason: Option<String>,
        at: i64,
        most: usize,
    ) -> Result<bool> {
        self.write(move |tx| {
            let known = tx.execute(
                "UPDATE memory SET reason = coalesce(?3, reason) WHERE user = ?1 AND body = ?2",
                params![user, body, reason],
            )?;
            if known > 0 {
                return Ok(true);
            }
            let count: i64 = tx.query_row(
                "SELECT count(*) FROM memory WHERE user = ?1",
                [user],
                |row| row.get(0),
            )?;
            if usize::try_from(count).unwrap_or(usize::MAX) >= most {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO memory (user, body, reason, at) VALUES (?1, ?2, ?3, ?4)",
                params![user, body, reason, at],
            )?;
            Ok(true)
        })
        .await
    }

    /// Keeps a conversation and drops those from before `oldest`.
    pub async fn keep_conversation(&self, kept: Conversation, oldest: i64) -> Result<()> {
        self.write(move |tx| {
            tx.execute("DELETE FROM conversation WHERE at < ?1", [oldest])?;
            tx.execute(
                "INSERT INTO conversation (at, user, question, answer, outcome) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![kept.at, kept.user, kept.question, kept.answer, kept.outcome],
            )?;
            Ok(())
        })
        .await
    }

    /// For when somebody withdraws from the terms.
    pub async fn forget_conversations(&self, user: u64) -> Result<usize> {
        self.write(move |tx| Ok(tx.execute("DELETE FROM conversation WHERE user = ?1", [user])?))
            .await
    }

    /// Only one's own.
    pub async fn forget_memory(&self, user: u64, id: i64) -> Result<bool> {
        self.write(move |tx| {
            let removed = tx.execute(
                "DELETE FROM memory WHERE user = ?1 AND id = ?2",
                params![user, id],
            )?;
            Ok(removed > 0)
        })
        .await
    }

    pub async fn forget_memories(&self, user: u64) -> Result<usize> {
        self.write(move |tx| Ok(tx.execute("DELETE FROM memory WHERE user = ?1", [user])?))
            .await
    }

    /// Everything stored about one person. Penalties, permission rules and what
    /// they created for others are the community's records, not theirs. How much
    /// they used on the present `day` stays until it is over, because it belongs
    /// to everybody's limit.
    pub async fn forget_user(&self, user: u64, day: i64) -> Result<usize> {
        self.write(move |tx| {
            let mut removed = 0;
            for table in [
                "user_settings",
                "relation",
                "entry",
                "memory",
                "conversation",
            ] {
                removed += tx.execute(&format!("DELETE FROM {table} WHERE user = ?1"), [user])?;
            }
            removed += tx.execute(
                "DELETE FROM usage WHERE user = ?1 AND day < ?2",
                params![user, day],
            )?;
            for table in ["outbox", "subscription"] {
                removed += tx.execute(
                    &format!("DELETE FROM {table} WHERE user = ?1 AND server = 0"),
                    [user],
                )?;
            }
            Ok(removed)
        })
        .await
    }

    /// Everything stored about one server.
    pub async fn forget_server(&self, server: u64) -> Result<usize> {
        if server == 0 {
            return Ok(0);
        }
        self.write(move |tx| {
            let mut removed = tx.execute(
                "DELETE FROM rule WHERE subject_kind = 'server' AND subject = ?1",
                [server],
            )?;
            for table in [
                "rule",
                "mode",
                "server_settings",
                "prefix",
                "seat",
                "knowledge",
                "activity",
                "outbox",
                "subscription",
            ] {
                removed +=
                    tx.execute(&format!("DELETE FROM {table} WHERE server = ?1"), [server])?;
            }
            Ok(removed)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use himeko_core::sanction::DEFAULT_CLEAN;
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Taste {
        speed: u16,
        voice: Option<String>,
    }

    #[tokio::test]
    async fn changes_made_at_once_all_count() {
        let store = Store::in_memory().await.unwrap();
        let (a, b) = tokio::join!(
            store.change_user(1, |taste: &mut Taste| taste.speed = 150),
            store.change_user(1, |taste: &mut Taste| taste.voice = Some("male".into())),
        );
        a.unwrap();
        b.unwrap();
        assert_eq!(
            store.user_settings::<Taste>(1).await.unwrap(),
            Taste {
                speed: 150,
                voice: Some("male".into())
            }
        );
        assert_eq!(
            store.user_settings::<Taste>(2).await.unwrap(),
            Taste::default()
        );
        assert_eq!(
            store.server_settings::<Taste>(1).await.unwrap(),
            Taste::default()
        );
    }

    #[tokio::test]
    async fn penalties_survive_and_only_a_pardon_clears_them() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("himeko.db");
        let store = Store::open(&path).await.unwrap();
        store.offend(1, 0, DEFAULT_CLEAN).await.unwrap();
        store.offend(1, 100, DEFAULT_CLEAN).await.unwrap();
        store.close().await.unwrap();
        let store = Store::open(&path).await.unwrap();
        assert_eq!(
            store.sanctions().await.unwrap(),
            [(
                1,
                Record {
                    offences: 2,
                    until: 700
                }
            )]
        );
        store.forget_user(1, 1_000_000).await.unwrap();
        assert_eq!(store.sanctions().await.unwrap().len(), 1);
        assert!(store.pardon(1).await.unwrap() && !store.pardon(1).await.unwrap());
    }

    #[tokio::test]
    async fn conversations_are_kept_for_a_while_and_go_with_their_person() {
        let store = Store::in_memory().await.unwrap();
        let said = |user, at| Conversation {
            at,
            user,
            question: "hỏi".into(),
            answer: "đáp".into(),
            outcome: "answer".into(),
        };
        for (user, at) in [(1, 10), (1, 20), (2, 30)] {
            store.keep_conversation(said(user, at), 0).await.unwrap();
        }
        // The first one is too old by now.
        store.keep_conversation(said(3, 40), 15).await.unwrap();
        assert_eq!(store.forget_conversations(1).await.unwrap(), 1);
        assert_eq!(store.forget_user(2, 1_000_000).await.unwrap(), 1);
        assert_eq!(store.forget_conversations(3).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn memories_belong_to_one_person() {
        let store = Store::in_memory().await.unwrap();
        let add = |user, body: &str, reason: Option<&str>| {
            store.remember(user, body.into(), reason.map(Into::into), 0, 2)
        };
        assert!(add(1, "đừng nhắc X", None).await.unwrap());
        assert!(add(1, "gọi là Chén", None).await.unwrap());
        assert!(!add(1, "thêm nữa", None).await.unwrap());
        // Known already: no second row, and the reason is filled in.
        assert!(add(1, "đừng nhắc X", Some("không thích")).await.unwrap());
        assert!(add(2, "đừng nhắc X", None).await.unwrap());
        let own = store.memories(1).await.unwrap();
        assert_eq!(own.len(), 2);
        assert_eq!(own[0].reason.as_deref(), Some("không thích"));
        assert!(!store.forget_memory(2, own[0].id).await.unwrap());
        assert!(store.forget_memory(1, own[0].id).await.unwrap());
        assert_eq!(store.forget_memories(1).await.unwrap(), 1);
        assert_eq!(store.memories(2).await.unwrap().len(), 1);
        store.forget_user(2, 1_000_000).await.unwrap();
        assert!(store.memories(2).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn usage_adds_up_by_day() {
        let store = Store::in_memory().await.unwrap();
        for user in [1, 1, 2] {
            store
                .spend(
                    100,
                    user,
                    Usage {
                        requests: 1,
                        units: 20,
                    },
                )
                .await
                .unwrap();
        }
        assert_eq!(
            store.usage(100, 1).await.unwrap(),
            Usage {
                requests: 2,
                units: 40
            }
        );
        assert_eq!(store.usage(101, 1).await.unwrap(), Usage::default());
        assert_eq!(
            store.usage_of_all(100).await.unwrap(),
            Usage {
                requests: 3,
                units: 60
            }
        );
        store.spend(140, 1, Usage::default()).await.unwrap();
        assert_eq!(store.usage_of_all(100).await.unwrap(), Usage::default());
    }

    #[tokio::test]
    async fn forgetting_one_server_leaves_the_others() {
        let store = Store::in_memory().await.unwrap();
        for server in [1, 2] {
            store
                .change_server(server, |taste: &mut Taste| taste.speed = 90)
                .await
                .unwrap();
            store
                .add_prefix(server, 0, "!".into(), false)
                .await
                .unwrap();
        }
        store.set_word("ko".into(), "không".into()).await.unwrap();
        assert_eq!(store.forget_server(1).await.unwrap(), 2);
        assert_eq!(store.server_settings::<Taste>(2).await.unwrap().speed, 90);
        assert_eq!(store.prefixes().await.unwrap().len(), 1);
        assert_eq!(store.forget_server(0).await.unwrap(), 0);
        assert_eq!(store.words().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn deleting_everything_does_not_refill_the_day() {
        let store = Store::in_memory().await.unwrap();
        let one = Usage {
            requests: 1,
            units: 0,
        };
        for day in [99, 100] {
            store.spend(day, 1, one).await.unwrap();
        }
        store.forget_user(1, 100).await.unwrap();
        assert_eq!(store.usage(99, 1).await.unwrap(), Usage::default());
        assert_eq!(store.usage(100, 1).await.unwrap(), one);
        assert_eq!(store.usage_of_all(100).await.unwrap(), one);
    }
}
