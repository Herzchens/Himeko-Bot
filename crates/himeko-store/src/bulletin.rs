//! Game news, who wants them, and what still has to be sent.

use std::collections::{BTreeMap, BTreeSet};

use himeko_core::bulletin::{Category, Item};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::{Result, Store};

/// Stands for every game or every category.
pub const ANY: &str = "*";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Instant,
    Digest,
    /// A digest, except for what cannot wait.
    Urgent,
}

impl Delivery {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Digest => "digest",
            Self::Urgent => "urgent",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Instant, Self::Digest, Self::Urgent]
            .into_iter()
            .find(|delivery| delivery.name() == name)
    }
}

/// A server's subscription has no user, a personal one no server and channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub server: u64,
    pub user: u64,
    pub channel: u64,
    /// An ID, or [`ANY`].
    pub game: String,
    pub category: String,
    pub delivery: Delivery,
}

/// What one look at a source brought.
pub struct Found {
    pub source: String,
    /// What to remember about the source, as JSON.
    pub state: String,
    pub items: Vec<Item>,
    /// `items` is everything that is valid now; what is missing has ended.
    pub complete: bool,
    /// Older news are kept but not sent. `None` on the first look.
    pub since: Option<i64>,
    pub now: i64,
    /// When the next digest goes out.
    pub digest: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct News {
    pub new: usize,
    pub changed: usize,
    /// Messages that now have to be sent or edited.
    pub queued: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub item: Item,
    pub detected: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub id: u64,
    pub item: Item,
    pub server: u64,
    pub user: u64,
    pub channel: u64,
    /// Goes alone and before the digests.
    pub urgent: bool,
    pub attempts: u32,
    /// The message to correct.
    pub sent: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub published: Option<i64>,
    pub detected: i64,
    pub queued: i64,
    pub delivered: i64,
}

struct Wanted {
    channel: u64,
    delivery: Delivery,
}

/// Who wants an item. The most exact subscription decides how.
fn wanted(tx: &Transaction<'_>, item: &Item) -> Result<BTreeMap<(u64, u64), Wanted>> {
    let mut query = tx.prepare_cached(
        "SELECT server, user, channel, delivery FROM subscription
         WHERE game IN (?1, '*') AND category IN (?2, '*')
         ORDER BY game = '*' DESC, category = '*' DESC",
    )?;
    let mut rows = query.query([item.game.as_str(), item.category.name()])?;
    let mut wanted = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let delivery: String = row.get(3)?;
        let delivery = Delivery::from_name(&delivery).unwrap_or(Delivery::Digest);
        wanted.insert(
            (row.get(0)?, row.get(1)?),
            Wanted {
                channel: row.get(2)?,
                delivery,
            },
        );
    }
    Ok(wanted)
}

fn queue(
    tx: &Transaction<'_>,
    found: &Found,
    bulletin: u64,
    item: &Item,
    fingerprint: &str,
) -> Result<usize> {
    let mut queued = 0;
    for ((server, user), wanted) in wanted(tx, item)? {
        let urgent = match wanted.delivery {
            Delivery::Instant => true,
            Delivery::Digest => false,
            Delivery::Urgent => item.is_urgent(found.now),
        };
        let due = if urgent { found.now } else { found.digest };
        queued += tx.execute(
            "INSERT OR IGNORE INTO outbox (bulletin, server, user, channel, urgent, due, queued, fingerprint)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![bulletin, server, user, wanted.channel, urgent, due, found.now, fingerprint],
        )?;
    }
    Ok(queued)
}

/// Messages that were sent alone are corrected without a new notification.
fn correct(
    tx: &Transaction<'_>,
    bulletin: u64,
    item: &Item,
    fingerprint: &str,
    now: i64,
) -> Result<usize> {
    tx.execute(
        "UPDATE bulletin SET fingerprint = ?2, body = ?3, expires = ?4 WHERE id = ?1",
        params![
            bulletin,
            fingerprint,
            serde_json::to_string(item)?,
            item.ends
        ],
    )?;
    Ok(tx.execute(
        "UPDATE outbox SET done = 0, due = ?2, attempts = 0 WHERE bulletin = ?1 AND sent IS NOT NULL AND fingerprint <> ?3",
        params![bulletin, now, fingerprint],
    )?)
}

fn record(tx: &Transaction<'_>, found: &Found) -> Result<News> {
    let mut news = News::default();
    let mut present = BTreeSet::new();
    for item in &found.items {
        present.insert((item.game.as_str(), item.identity.as_str()));
        let known: Option<(u64, String, String)> = tx
            .query_row(
                "SELECT id, fingerprint, category FROM bulletin WHERE game = ?1 AND identity = ?2",
                params![item.game, item.identity],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let fingerprint = item.fingerprint();
        match known {
            None => {
                tx.execute(
                    "INSERT INTO bulletin (game, category, identity, fingerprint, body, published, detected, expires)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![item.game, item.category.name(), item.identity, fingerprint, serde_json::to_string(item)?, item.published, found.now, item.ends],
                )?;
                let id = tx.query_row("SELECT last_insert_rowid()", [], |row| row.get(0))?;
                news.new += 1;
                let recent = found
                    .since
                    .is_some_and(|since| item.published.is_none_or(|published| published >= since));
                let over = item.ends.is_some_and(|ends| ends <= found.now);
                if recent && !over {
                    news.queued += queue(tx, found, id, item, &fingerprint)?;
                }
            }
            Some((id, before, category)) if before != fingerprint => {
                // A new title may sort differently; subscribers keep what they got.
                let mut item = item.clone();
                item.category = Category::from_name(&category).unwrap_or(item.category);
                news.queued += correct(tx, id, &item, &fingerprint, found.now)?;
                news.changed += 1;
            }
            Some(_) => {}
        }
    }
    if found.complete {
        let mut query = tx.prepare_cached(
            "SELECT id, body FROM bulletin WHERE json_extract(body, '$.source') = ?1 AND (expires IS NULL OR expires > ?2)",
        )?;
        let rows = query.query_map(params![found.source, found.now], |row| {
            Ok((row.get::<_, u64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows.collect::<Result<Vec<_>, _>>()? {
            let mut item: Item = serde_json::from_str(&row.1)?;
            if !present.contains(&(item.game.as_str(), item.identity.as_str())) {
                item.ends = Some(found.now);
                let fingerprint = item.fingerprint();
                news.queued += correct(tx, row.0, &item, &fingerprint, found.now)?;
                news.changed += 1;
            }
        }
    }
    Ok(news)
}

fn known(row: &Row<'_>) -> rusqlite::Result<(String, i64)> {
    Ok((row.get(0)?, row.get(1)?))
}

fn parsed(rows: impl Iterator<Item = rusqlite::Result<(String, i64)>>) -> Result<Vec<Known>> {
    rows.map(|row| {
        let (body, detected) = row?;
        Ok(Known {
            item: serde_json::from_str(&body)?,
            detected,
        })
    })
    .collect()
}

fn due(connection: &Connection, now: i64, limit: usize) -> Result<Vec<Due>> {
    let mut query = connection.prepare_cached(
        "SELECT outbox.id, body, server, user, channel, urgent, attempts, sent FROM outbox
         JOIN bulletin ON bulletin.id = outbox.bulletin
         WHERE done = 0 AND due <= ?1 ORDER BY urgent DESC, due, outbox.id LIMIT ?2",
    )?;
    let mut rows = query.query(params![now, limit])?;
    let (mut due, mut broken) = (Vec::new(), Vec::new());
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let body: String = row.get(1)?;
        let item = match serde_json::from_str(&body) {
            Ok(item) => item,
            Err(error) => {
                tracing::error!(id, %error, "a stored piece of news cannot be read and is not sent");
                broken.push(id);
                continue;
            }
        };
        due.push(Due {
            id,
            item,
            server: row.get(2)?,
            user: row.get(3)?,
            channel: row.get(4)?,
            urgent: row.get(5)?,
            attempts: row.get(6)?,
            sent: row.get(7)?,
        });
    }
    drop(rows);
    // It would come back every time and keep everybody else waiting.
    for id in broken {
        connection.execute("UPDATE outbox SET done = 1 WHERE id = ?1", [id])?;
    }
    Ok(due)
}

impl Store {
    pub async fn source(&self, name: String) -> Result<Option<String>> {
        self.call(move |connection| {
            Ok(connection
                .query_row("SELECT body FROM source WHERE name = ?1", [name], |row| {
                    row.get(0)
                })
                .optional()?)
        })
        .await
    }

    pub async fn remember_source(&self, name: String, state: String) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO source VALUES (?1, ?2)",
                params![name, state],
            )?;
            Ok(())
        })
        .await
    }

    /// News, the messages they cause and the state of the source are written
    /// together: after a crash nothing is lost and nothing is announced twice.
    pub async fn record_news(&self, found: Found) -> Result<News> {
        self.write(move |tx| {
            let news = record(tx, &found)?;
            tx.execute(
                "INSERT OR REPLACE INTO source VALUES (?1, ?2)",
                params![found.source, found.state],
            )?;
            Ok(news)
        })
        .await
    }

    pub async fn due_messages(&self, now: i64, limit: usize) -> Result<Vec<Due>> {
        self.call(move |connection| due(connection, now, limit))
            .await
    }

    pub async fn next_message(&self) -> Result<Option<i64>> {
        self.call(|connection| {
            Ok(
                connection.query_row("SELECT min(due) FROM outbox WHERE done = 0", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .await
    }

    /// `message` is remembered for corrections; a digest has none.
    pub async fn delivered(
        &self,
        sent: Vec<(u64, String)>,
        channel: u64,
        message: Option<u64>,
        now: i64,
    ) -> Result<()> {
        self.write(move |tx| {
            for (id, fingerprint) in sent {
                // Corrected while it was being sent: it stays due.
                tx.execute(
                    "UPDATE outbox SET channel = ?2, sent = ?3, delivered = coalesce(delivered, ?4), fingerprint = ?5,
                     done = (SELECT bulletin.fingerprint = ?5 FROM bulletin WHERE bulletin.id = outbox.bulletin) OR ?3 IS NULL
                     WHERE id = ?1",
                    params![id, channel, message, now, fingerprint],
                )?;
            }
            Ok(())
        })
        .await
    }

    /// Tries again at `next`, or never.
    pub async fn undelivered(&self, ids: Vec<u64>, next: Option<i64>) -> Result<()> {
        self.write(move |tx| {
            for id in ids {
                tx.execute(
                    "UPDATE outbox SET attempts = attempts + 1, due = coalesce(?2, due), done = ?2 IS NULL WHERE id = ?1",
                    params![id, next],
                )?;
            }
            Ok(())
        })
        .await
    }

    pub async fn subscribe(&self, new: Subscription) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO subscription (server, user, game, category, channel, delivery) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![new.server, new.user, new.game, new.category, new.channel, new.delivery.name()],
            )?;
            Ok(())
        })
        .await
    }

    /// Without a category, every subscription for the game goes. What still
    /// waits for the digest goes with them.
    pub async fn unsubscribe(
        &self,
        server: u64,
        user: u64,
        game: String,
        category: Option<String>,
    ) -> Result<usize> {
        self.write(move |tx| {
            let removed = tx.execute(
                "DELETE FROM subscription WHERE server = ?1 AND user = ?2 AND game = ?3 AND (?4 IS NULL OR category = ?4)",
                params![server, user, game, category],
            )?;
            tx.execute(
                "DELETE FROM outbox WHERE server = ?1 AND user = ?2 AND done = 0 AND sent IS NULL AND NOT EXISTS (
                   SELECT 1 FROM subscription JOIN bulletin ON bulletin.id = outbox.bulletin
                   WHERE subscription.server = ?1 AND subscription.user = ?2
                     AND subscription.game IN (bulletin.game, '*') AND subscription.category IN (bulletin.category, '*'))",
                params![server, user],
            )?;
            Ok(removed)
        })
        .await
    }

    pub async fn subscriptions(&self, server: u64, user: u64) -> Result<Vec<Subscription>> {
        self.call(move |connection| {
            let mut query = connection.prepare_cached("SELECT game, category, channel, delivery FROM subscription WHERE server = ?1 AND user = ?2 ORDER BY game, category")?;
            let rows = query.query_map(params![server, user], |row| {
                let delivery: String = row.get(3)?;
                Ok(Subscription {
                    server,
                    user,
                    game: row.get(0)?,
                    category: row.get(1)?,
                    channel: row.get(2)?,
                    delivery: Delivery::from_name(&delivery).unwrap_or(Delivery::Digest),
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
    }

    /// The latest news that are not over.
    pub async fn news(
        &self,
        game: Option<String>,
        category: Option<Category>,
        now: i64,
        limit: usize,
    ) -> Result<Vec<Known>> {
        self.call(move |connection| {
            let mut query = connection.prepare_cached(
                "SELECT body, detected FROM bulletin WHERE (?1 IS NULL OR game = ?1) AND (?2 IS NULL OR category = ?2)
                 AND (expires IS NULL OR expires > ?3) ORDER BY coalesce(published, detected) DESC, id DESC LIMIT ?4",
            )?;
            parsed(query.query_map(params![game, category.map(Category::name), now, limit], known)?)
        })
        .await
    }

    /// What starts or ends next, as far as the sources say when.
    pub async fn calendar(
        &self,
        game: Option<String>,
        now: i64,
        limit: usize,
    ) -> Result<Vec<Known>> {
        self.call(move |connection| {
            let mut query = connection.prepare_cached(
                "SELECT body, detected FROM bulletin WHERE (?1 IS NULL OR game = ?1) AND expires > ?2 ORDER BY expires LIMIT ?3",
            )?;
            parsed(query.query_map(params![game, now, limit], known)?)
        })
        .await
    }

    /// When recent messages were published, detected, queued and sent.
    pub async fn delivery_times(&self, since: i64) -> Result<Vec<Times>> {
        self.call(move |connection| {
            let mut query = connection.prepare_cached(
                "SELECT published, detected, queued, delivered FROM outbox JOIN bulletin ON bulletin.id = outbox.bulletin
                 WHERE delivered >= ?1 AND urgent = 1 ORDER BY delivered DESC LIMIT 5000",
            )?;
            let rows = query.query_map([since], |row| Ok(Times { published: row.get(0)?, detected: row.get(1)?, queued: row.get(2)?, delivered: row.get(3)? }))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
    }

    /// News without a date are kept: forgetting them would make them new again.
    pub async fn forget_old_news(&self, before: i64) -> Result<usize> {
        self.write(move |tx| {
            tx.execute(
                "DELETE FROM outbox WHERE done = 1 AND delivered < ?1",
                [before],
            )?;
            Ok(tx.execute(
                "DELETE FROM bulletin WHERE published < ?1 AND detected < ?1",
                [before],
            )?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(identity: &str, published: Option<i64>) -> Item {
        Item {
            game: "hsr".into(),
            category: Category::Code,
            identity: identity.into(),
            title: identity.into(),
            summary: String::new(),
            url: None,
            image: None,
            source: "test".into(),
            published,
            starts: None,
            ends: None,
        }
    }

    fn found(items: Vec<Item>, since: Option<i64>, now: i64) -> Found {
        Found {
            source: "test".into(),
            state: "{}".into(),
            items,
            complete: true,
            since,
            now,
            digest: 5000,
        }
    }

    async fn subscribe(store: &Store, user: u64, game: &str, category: &str, delivery: Delivery) {
        let new = Subscription {
            server: 0,
            user,
            channel: 0,
            game: game.into(),
            category: category.into(),
            delivery,
        };
        store.subscribe(new).await.unwrap();
    }

    #[tokio::test]
    async fn the_first_look_and_old_news_are_silent() {
        let store = Store::in_memory().await.unwrap();
        subscribe(&store, 1, ANY, ANY, Delivery::Instant).await;
        let first = store
            .record_news(found(vec![item("A", None)], None, 1000))
            .await
            .unwrap();
        assert_eq!(
            first,
            News {
                new: 1,
                changed: 0,
                queued: 0
            }
        );
        let next = vec![item("A", None), item("B", Some(10)), item("C", Some(950))];
        let second = store
            .record_news(found(next, Some(900), 1100))
            .await
            .unwrap();
        assert_eq!((second.new, second.queued), (2, 1));
        assert_eq!(
            store.due_messages(1100, 10).await.unwrap()[0].item.identity,
            "C"
        );
    }

    #[tokio::test]
    async fn the_most_exact_subscription_decides_and_nobody_gets_it_twice() {
        let store = Store::in_memory().await.unwrap();
        subscribe(&store, 1, ANY, ANY, Delivery::Instant).await;
        subscribe(&store, 1, "hsr", "code", Delivery::Digest).await;
        subscribe(&store, 2, "hsr", ANY, Delivery::Urgent).await;
        subscribe(&store, 3, "genshin", ANY, Delivery::Instant).await;
        let news = store
            .record_news(found(vec![item("A", None)], Some(0), 1000))
            .await
            .unwrap();
        assert_eq!(news.queued, 2);
        let now = store.due_messages(1000, 10).await.unwrap();
        assert_eq!(now.iter().map(|due| due.user).collect::<Vec<_>>(), [2]);
        assert_eq!(store.due_messages(5000, 10).await.unwrap().len(), 2);
        assert_eq!(
            store.unsubscribe(0, 1, "hsr".into(), None).await.unwrap(),
            1
        );
        assert_eq!(
            store.due_messages(5000, 10).await.unwrap().len(),
            2,
            "the general subscription still wants it"
        );
        store.unsubscribe(0, 1, ANY.into(), None).await.unwrap();
        assert_eq!(store.due_messages(5000, 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn news_that_cannot_be_read_keeps_nobody_waiting() {
        let store = Store::in_memory().await.unwrap();
        subscribe(&store, 1, ANY, ANY, Delivery::Instant).await;
        store
            .record_news(found(vec![item("A", None), item("B", None)], Some(0), 1000))
            .await
            .unwrap();
        store
            .write(|tx| {
                tx.execute("UPDATE bulletin SET body = '{' WHERE identity = 'A'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        let due = store.due_messages(1000, 10).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].item.identity, "B");
        store
            .delivered(
                vec![(due[0].id, due[0].item.fingerprint())],
                77,
                Some(88),
                1002,
            )
            .await
            .unwrap();
        assert_eq!(store.next_message().await.unwrap(), None);
    }

    #[tokio::test]
    async fn corrections_edit_what_was_sent_and_missing_codes_end() {
        let store = Store::in_memory().await.unwrap();
        subscribe(&store, 1, "hsr", "code", Delivery::Instant).await;
        store
            .record_news(found(vec![item("A", None)], Some(0), 1000))
            .await
            .unwrap();
        let due = store.due_messages(1000, 10).await.unwrap().remove(0);
        store
            .delivered(vec![(due.id, due.item.fingerprint())], 77, Some(88), 1002)
            .await
            .unwrap();
        assert!(store.due_messages(9999, 10).await.unwrap().is_empty());

        let better = Item {
            summary: "Jade x50".into(),
            ..item("A", None)
        };
        assert_eq!(
            store
                .record_news(found(vec![better.clone()], Some(0), 1100))
                .await
                .unwrap(),
            News {
                new: 0,
                changed: 1,
                queued: 1
            }
        );
        let edit = store.due_messages(1100, 10).await.unwrap().remove(0);
        assert_eq!(
            (edit.sent, edit.channel, edit.item.summary.as_str()),
            (Some(88), 77, "Jade x50")
        );

        // It ends while the correction is on its way: one more edit is due.
        store
            .record_news(found(Vec::new(), Some(0), 1200))
            .await
            .unwrap();
        store
            .delivered(vec![(edit.id, edit.item.fingerprint())], 77, Some(88), 1201)
            .await
            .unwrap();
        let last = store.due_messages(1201, 10).await.unwrap().remove(0);
        assert_eq!(last.item.ends, Some(1200));
        assert!(store.news(None, None, 1201, 10).await.unwrap().is_empty());
        let times = store.delivery_times(0).await.unwrap();
        assert_eq!((times[0].queued, times[0].delivered), (1000, 1002));
    }

    #[tokio::test]
    async fn failures_wait_and_give_up() {
        let store = Store::in_memory().await.unwrap();
        subscribe(&store, 1, ANY, ANY, Delivery::Instant).await;
        store
            .record_news(found(vec![item("A", None)], Some(0), 1000))
            .await
            .unwrap();
        let id = store.due_messages(1000, 10).await.unwrap()[0].id;
        store.undelivered(vec![id], Some(1060)).await.unwrap();
        assert!(store.due_messages(1059, 10).await.unwrap().is_empty());
        assert_eq!(store.next_message().await.unwrap(), Some(1060));
        assert_eq!(store.due_messages(1060, 10).await.unwrap()[0].attempts, 1);
        store.undelivered(vec![id], None).await.unwrap();
        assert_eq!(store.next_message().await.unwrap(), None);
    }

    #[tokio::test]
    async fn old_news_go_but_undated_codes_stay() {
        let store = Store::in_memory().await.unwrap();
        store
            .record_news(found(vec![item("A", None), item("B", Some(5))], None, 10))
            .await
            .unwrap();
        assert_eq!(store.forget_old_news(100).await.unwrap(), 1);
        assert_eq!(
            store.news(None, None, 0, 10).await.unwrap()[0]
                .item
                .identity,
            "A"
        );
    }
}
