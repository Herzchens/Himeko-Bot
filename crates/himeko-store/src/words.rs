//! The dictionary, command prefixes and written knowledge.

use himeko_core::policy::Rule;
use himeko_core::text::dictionary::normal_key;
use rusqlite::{OptionalExtension, params};

use crate::{Result, Store};

/// A voice channel, who called Himeko in, and the text channel it was from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub channel: u64,
    pub owner: u64,
    pub text: u64,
}

impl Store {
    /// Takes over words and rules, once for each source. Existing words stay.
    pub async fn import(
        &self,
        source: &'static str,
        words: Vec<(String, String)>,
        rules: Vec<Rule>,
        now: i64,
    ) -> Result<bool> {
        self.write(move |tx| {
            if tx.execute(
                "INSERT OR IGNORE INTO imported VALUES (?1, ?2)",
                params![source, now],
            )? == 0
            {
                return Ok(false);
            }
            for (written, spoken) in words {
                let key = normal_key(&written);
                tx.execute(
                    "INSERT OR IGNORE INTO word VALUES (?1, ?2, ?3)",
                    params![key, written, spoken],
                )?;
            }
            for rule in rules {
                crate::access::insert(tx, &rule)?;
            }
            Ok(true)
        })
        .await
    }

    pub async fn words(&self) -> Result<Vec<(String, String)>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT written, spoken FROM word ORDER BY key")?;
            let words = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(words.collect::<Result<_, _>>()?)
        })
        .await
    }

    /// Returns what the word was read as before.
    pub async fn set_word(&self, written: String, spoken: String) -> Result<Option<String>> {
        self.write(move |tx| {
            let key = normal_key(&written);
            let before = tx
                .query_row("SELECT spoken FROM word WHERE key = ?1", [&key], |row| {
                    row.get(0)
                })
                .optional()?;
            tx.execute(
                "INSERT OR REPLACE INTO word VALUES (?1, ?2, ?3)",
                params![key, written, spoken],
            )?;
            Ok(before)
        })
        .await
    }

    pub async fn remove_word(&self, written: &str) -> Result<bool> {
        let key = normal_key(written);
        self.write(move |tx| Ok(tx.execute("DELETE FROM word WHERE key = ?1", [key])? > 0))
            .await
    }

    /// Prefixes that other bots listen to, by server. Bot 0 was added by hand.
    pub async fn prefixes(&self) -> Result<Vec<(u64, u64, String)>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT server, bot, prefix FROM prefix")?;
            let prefixes =
                query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(prefixes.collect::<Result<_, _>>()?)
        })
        .await
    }

    pub async fn add_prefix(
        &self,
        server: u64,
        bot: u64,
        prefix: String,
        learned: bool,
    ) -> Result<bool> {
        self.write(move |tx| {
            let values = params![server, bot, prefix, learned];
            Ok(tx.execute("INSERT OR IGNORE INTO prefix (server, bot, prefix, learned) VALUES (?1, ?2, ?3, ?4)", values)? > 0)
        })
        .await
    }

    pub async fn remove_prefix(&self, server: u64, prefix: String) -> Result<bool> {
        self.write(move |tx| {
            Ok(tx.execute(
                "DELETE FROM prefix WHERE server = ?1 AND prefix = ?2",
                params![server, prefix],
            )? > 0)
        })
        .await
    }

    /// Where Himeko is in a server, until `forget_place`.
    pub async fn keep_place(&self, server: u64, account: u8, place: Place) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO seat VALUES (?1, ?2, ?3, ?4, ?5)",
                params![server, account, place.channel, place.owner, place.text],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn place(&self, server: u64, account: u8) -> Result<Option<Place>> {
        self.call(move |connection| {
            let found = connection.query_row(
                "SELECT channel, owner, text FROM seat WHERE server = ?1 AND account = ?2",
                params![server, account],
                |row| {
                    Ok(Place {
                        channel: row.get(0)?,
                        owner: row.get(1)?,
                        text: row.get(2)?,
                    })
                },
            );
            Ok(found.optional()?)
        })
        .await
    }

    pub async fn forget_place(&self, server: u64, account: u8) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "DELETE FROM seat WHERE server = ?1 AND account = ?2",
                params![server, account],
            )?;
            Ok(())
        })
        .await
    }

    /// Name, address it came from and text.
    pub async fn knowledge(&self, server: u64) -> Result<Vec<(String, Option<String>, String)>> {
        self.call(move |connection| {
            let mut query = connection.prepare(
                "SELECT name, source, body FROM knowledge WHERE server = ?1 ORDER BY name",
            )?;
            let found =
                query.query_map([server], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(found.collect::<Result<_, _>>()?)
        })
        .await
    }

    pub async fn set_knowledge(
        &self,
        server: u64,
        name: String,
        source: Option<String>,
        body: String,
        now: i64,
    ) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO knowledge VALUES (?1, ?2, ?3, ?4, ?5)",
                params![server, name, source, body, now],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn remove_knowledge(&self, server: u64, name: String) -> Result<bool> {
        self.write(move |tx| {
            Ok(tx.execute(
                "DELETE FROM knowledge WHERE server = ?1 AND name = ?2",
                params![server, name],
            )? > 0)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_word_is_one_entry_whatever_its_case() {
        let store = Store::in_memory().await.unwrap();
        assert_eq!(
            store.set_word("ĐM".into(), "đệ mờ".into()).await.unwrap(),
            None
        );
        assert_eq!(
            store.set_word("đm".into(), "đùa mà".into()).await.unwrap(),
            Some("đệ mờ".into())
        );
        store
            .set_word("<(\")".into(), "chim cánh cụt".into())
            .await
            .unwrap();
        assert_eq!(store.words().await.unwrap().len(), 2);
        assert!(store.remove_word("Đm").await.unwrap() && !store.remove_word("đm").await.unwrap());
    }

    #[tokio::test]
    async fn prefixes_and_knowledge_belong_to_one_server() {
        let store = Store::in_memory().await.unwrap();
        assert!(store.add_prefix(1, 50, "!".into(), true).await.unwrap());
        assert!(!store.add_prefix(1, 50, "!".into(), true).await.unwrap());
        store.add_prefix(2, 0, "!".into(), false).await.unwrap();
        assert!(store.remove_prefix(1, "!".into()).await.unwrap());
        assert_eq!(store.prefixes().await.unwrap(), [(2, 0, "!".into())]);

        store
            .set_knowledge(1, "luật".into(), None, "cũ".into(), 1)
            .await
            .unwrap();
        store
            .set_knowledge(1, "luật".into(), None, "mới".into(), 2)
            .await
            .unwrap();
        assert_eq!(
            store.knowledge(1).await.unwrap(),
            [("luật".into(), None, "mới".into())]
        );
        assert!(store.knowledge(2).await.unwrap().is_empty());
        assert!(!store.remove_knowledge(2, "luật".into()).await.unwrap());
    }

    #[tokio::test]
    async fn a_place_is_kept_for_one_account_in_one_server() {
        let store = Store::in_memory().await.unwrap();
        let place = |channel| Place {
            channel,
            owner: 5,
            text: 6,
        };
        store.keep_place(1, 0, place(10)).await.unwrap();
        store.keep_place(1, 0, place(11)).await.unwrap();
        store.keep_place(1, 3, place(12)).await.unwrap();
        store.keep_place(2, 0, place(20)).await.unwrap();
        store.forget_place(2, 0).await.unwrap();
        assert_eq!(store.place(1, 0).await.unwrap(), Some(place(11)));
        assert_eq!(store.place(1, 3).await.unwrap(), Some(place(12)));
        assert_eq!(store.place(2, 0).await.unwrap(), None);
        store.forget_place(1, 3).await.unwrap();
        assert_eq!(store.place(1, 0).await.unwrap(), Some(place(11)));
        store.forget_server(1).await.unwrap();
        assert_eq!(store.place(1, 0).await.unwrap(), None);
    }
}
