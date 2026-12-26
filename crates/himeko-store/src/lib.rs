//! What Himeko remembers, in SQLite.
//!
//! One thread owns the connection and takes work from a bounded queue, so the
//! async workers never wait for the disk. Every change is one transaction.

mod access;
mod activity;
mod backup;
mod bulletin;
mod people;
mod schema;
mod words;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};
use tokio::sync::{mpsc, oneshot};

pub use activity::{Activity, Kind, NewActivity};
pub use bulletin::{ANY, Delivery, Due, Found, Known, News, Subscription, Times};
pub use people::{Conversation, Memory, Usage};
pub use words::Place;

const QUEUE: usize = 64;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("cannot start the database thread: {0}")]
    Thread(#[from] std::io::Error),
    #[error("stored data cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the database was written by a newer version (schema {0})")]
    Newer(i64),
    #[error("the database is damaged: {0}")]
    Damaged(String),
    #[error("the database is closed")]
    Closed,
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

enum Message {
    Run(Job),
    Close(oneshot::Sender<Result<()>>),
}

/// Clones share one connection. Work that was queued runs to its end even if
/// the caller stops waiting.
#[derive(Clone)]
pub struct Store {
    queue: mpsc::Sender<Message>,
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self> {
        Self::start(Some(path.to_owned())).await
    }

    pub async fn in_memory() -> Result<Self> {
        Self::start(None).await
    }

    async fn start(path: Option<PathBuf>) -> Result<Self> {
        let (queue, mut jobs) = mpsc::channel(QUEUE);
        let (ready, opened) = oneshot::channel();
        std::thread::Builder::new()
            .name("store".into())
            .spawn(move || {
                let mut connection = match connect(path.as_deref()) {
                    Ok(connection) => connection,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Some(message) = jobs.blocking_recv() {
                    match message {
                        // A panic drops the transaction, which rolls it back.
                        Message::Run(job) => {
                            if catch_unwind(AssertUnwindSafe(|| job(&mut connection))).is_err() {
                                tracing::error!("a database operation panicked");
                            }
                        }
                        Message::Close(reply) => {
                            jobs.close();
                            let _ =
                                reply.send(connection.close().map_err(|(_, error)| error.into()));
                            return;
                        }
                    }
                }
            })?;
        opened.await.map_err(|_| Error::Closed)??;
        Ok(Self { queue })
    }

    /// Finishes what is queued and closes the file for every clone.
    pub async fn close(&self) -> Result<()> {
        let (reply, closed) = oneshot::channel();
        self.queue
            .send(Message::Close(reply))
            .await
            .map_err(|_| Error::Closed)?;
        closed.await.map_err(|_| Error::Closed)?
    }

    pub async fn check(&self) -> Result<()> {
        self.call(|connection| quick_check(connection)).await
    }

    async fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, done) = oneshot::channel();
        let job: Job = Box::new(move |connection| {
            let _ = reply.send(work(connection));
        });
        self.queue
            .send(Message::Run(job))
            .await
            .map_err(|_| Error::Closed)?;
        done.await.map_err(|_| Error::Closed)?
    }

    /// All or nothing.
    async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.call(move |connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let value = work(&transaction)?;
            transaction.commit()?;
            Ok(value)
        })
        .await
    }
}

fn quick_check(connection: &Connection) -> Result<()> {
    let found: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if found == "ok" {
        Ok(())
    } else {
        Err(Error::Damaged(found))
    }
}

fn connect(path: Option<&Path>) -> Result<Connection> {
    let mut connection = match path {
        Some(path) => Connection::open(path)?,
        None => Connection::open_in_memory()?,
    };
    connection.busy_timeout(Duration::from_secs(5))?;
    schema::check_version(&connection)?;
    connection.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "trusted_schema", false)?;
    schema::migrate(&mut connection)?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_failed_or_panicking_change_leaves_nothing_behind() {
        let store = Store::in_memory().await.unwrap();
        let insert = "INSERT INTO imported VALUES ('x', 1)";
        let failed = store
            .write(move |tx| {
                tx.execute(insert, [])?;
                Err::<(), _>(Error::Damaged("stop".into()))
            })
            .await;
        assert!(matches!(failed, Err(Error::Damaged(_))));
        let panicked: Result<()> = store
            .write(move |tx| {
                tx.execute(insert, [])?;
                panic!("stop")
            })
            .await;
        assert!(matches!(panicked, Err(Error::Closed)));
        let count: i64 = store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM imported", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(count, 0);
        store.check().await.unwrap();
        store.close().await.unwrap();
        assert!(matches!(store.check().await, Err(Error::Closed)));
    }

    #[tokio::test]
    async fn a_newer_database_is_refused_untouched() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("himeko.db");
        Store::open(&path).await.unwrap().close().await.unwrap();
        // Opening twice does not migrate twice.
        Store::open(&path).await.unwrap().close().await.unwrap();
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(Store::open(&path).await, Err(Error::Newer(99))));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
