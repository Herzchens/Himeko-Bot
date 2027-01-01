//! Migrations, counted in `PRAGMA user_version`.

use rusqlite::{Connection, TransactionBehavior};

use crate::{Error, Result};

/// Only ever appended to: a released step is never edited.
pub(crate) const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7];

/// Server 0 stands for the bot owner's own, global scope.
const V1: &str = "
CREATE TABLE rule (
    server INTEGER NOT NULL,
    subject_kind TEXT NOT NULL,
    subject INTEGER NOT NULL,
    target_kind TEXT NOT NULL,
    target TEXT NOT NULL,
    effect TEXT NOT NULL,
    PRIMARY KEY (server, subject_kind, subject, target_kind, target, effect)
) STRICT, WITHOUT ROWID;

CREATE TABLE mode (
    server INTEGER NOT NULL,
    feature TEXT NOT NULL,
    mode TEXT NOT NULL,
    PRIMARY KEY (server, feature)
) STRICT, WITHOUT ROWID;

CREATE TABLE server_settings (server INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
CREATE TABLE user_settings (user INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;

CREATE TABLE word (
    key TEXT PRIMARY KEY,
    written TEXT NOT NULL,
    spoken TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE sanction (
    user INTEGER PRIMARY KEY,
    offences INTEGER NOT NULL,
    until INTEGER NOT NULL
) STRICT;

CREATE TABLE prefix (
    server INTEGER NOT NULL,
    bot INTEGER NOT NULL,
    prefix TEXT NOT NULL,
    learned INTEGER NOT NULL,
    PRIMARY KEY (server, prefix, bot)
) STRICT, WITHOUT ROWID;

CREATE TABLE knowledge (
    server INTEGER NOT NULL,
    name TEXT NOT NULL,
    source TEXT,
    body TEXT NOT NULL,
    updated INTEGER NOT NULL,
    PRIMARY KEY (server, name)
) STRICT, WITHOUT ROWID;

-- Polls, votes, suggestions, giveaways and lobbies.
CREATE TABLE activity (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    server INTEGER NOT NULL,
    channel INTEGER NOT NULL,
    message INTEGER,
    creator INTEGER NOT NULL,
    body TEXT NOT NULL,
    open INTEGER NOT NULL DEFAULT 1,
    closes INTEGER
) STRICT;
CREATE INDEX activity_due ON activity (closes) WHERE open = 1 AND closes IS NOT NULL;
CREATE INDEX activity_server ON activity (server, kind, open);

CREATE TABLE entry (
    activity INTEGER NOT NULL REFERENCES activity (id) ON DELETE CASCADE,
    user INTEGER NOT NULL,
    choice INTEGER NOT NULL,
    PRIMARY KEY (activity, user, choice)
) STRICT, WITHOUT ROWID;

CREATE TABLE usage (
    day INTEGER NOT NULL,
    user INTEGER NOT NULL,
    requests INTEGER NOT NULL,
    units INTEGER NOT NULL,
    PRIMARY KEY (day, user)
) STRICT, WITHOUT ROWID;

CREATE TABLE source (
    name TEXT PRIMARY KEY,
    body TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE bulletin (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    game TEXT NOT NULL,
    category TEXT NOT NULL,
    identity TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    body TEXT NOT NULL,
    published INTEGER,
    detected INTEGER NOT NULL,
    expires INTEGER,
    UNIQUE (game, identity)
) STRICT;
CREATE INDEX bulletin_recent ON bulletin (game, detected);

CREATE TABLE subscription (
    server INTEGER NOT NULL,
    user INTEGER NOT NULL,
    game TEXT NOT NULL,
    category TEXT NOT NULL,
    channel INTEGER NOT NULL,
    delivery TEXT NOT NULL,
    PRIMARY KEY (server, user, game, category)
) STRICT, WITHOUT ROWID;

-- One row for each message that has to exist. `sent` is the message ID.
CREATE TABLE outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bulletin INTEGER NOT NULL REFERENCES bulletin (id) ON DELETE CASCADE,
    server INTEGER NOT NULL,
    user INTEGER NOT NULL,
    channel INTEGER NOT NULL,
    urgent INTEGER NOT NULL,
    due INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    fingerprint TEXT NOT NULL,
    queued INTEGER NOT NULL,
    sent INTEGER,
    delivered INTEGER,
    done INTEGER NOT NULL DEFAULT 0,
    UNIQUE (bulletin, server, user)
) STRICT;
CREATE INDEX outbox_due ON outbox (urgent DESC, due) WHERE done = 0;

CREATE TABLE imported (source TEXT PRIMARY KEY, at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
";

/// What people asked Himeko to remember about them.
const V2: &str = "
CREATE TABLE memory (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user INTEGER NOT NULL,
    body TEXT NOT NULL,
    reason TEXT,
    at INTEGER NOT NULL,
    UNIQUE (user, body)
) STRICT;
";

/// The voice channels Himeko is in, so that she returns after a restart.
const V4: &str = "
CREATE TABLE room (
    server INTEGER PRIMARY KEY,
    channel INTEGER NOT NULL,
    owner INTEGER NOT NULL,
    text INTEGER NOT NULL
) STRICT;
";

/// The language in which a board was made, and a way to find it by its message.
const V5: &str = "
ALTER TABLE activity ADD COLUMN locale TEXT;
CREATE INDEX activity_message ON activity (message) WHERE open = 1;
";

/// Several bot accounts can each be in another voice channel of a server.
const V6: &str = "
CREATE TABLE seat (
    server INTEGER NOT NULL,
    account INTEGER NOT NULL,
    channel INTEGER NOT NULL,
    owner INTEGER NOT NULL,
    text INTEGER NOT NULL,
    PRIMARY KEY (server, account)
) STRICT, WITHOUT ROWID;
INSERT INTO seat SELECT server, 0, channel, owner, text FROM room;
DROP TABLE room;
";

/// How Himeko feels about somebody, as numbers and kinds of events.
const V7: &str = "
CREATE TABLE relation (user INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
";

/// Questions and answers, kept for a while to see what goes wrong.
const V3: &str = "
CREATE TABLE conversation (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    user INTEGER NOT NULL,
    question TEXT NOT NULL,
    answer TEXT NOT NULL,
    outcome TEXT NOT NULL
) STRICT;
CREATE INDEX conversation_at ON conversation (at);
CREATE INDEX conversation_user ON conversation (user);
";

/// A database written by a newer version is refused before it is touched.
pub(crate) fn check_version(connection: &Connection) -> Result<usize> {
    let found: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    usize::try_from(found)
        .ok()
        .filter(|found| *found <= MIGRATIONS.len())
        .ok_or(Error::Newer(found))
}

pub(crate) fn migrate(connection: &mut Connection) -> Result<()> {
    for (step, sql) in MIGRATIONS
        .iter()
        .enumerate()
        .skip(check_version(connection)?)
    {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(
            None,
            "user_version",
            i64::try_from(step + 1).unwrap_or(i64::MAX),
        )?;
        transaction.commit()?;
    }
    Ok(())
}
