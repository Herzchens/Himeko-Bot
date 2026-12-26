//! Copies that were proven to open.

use std::path::{Path, PathBuf};

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};

use crate::{Error, Result, Store, quick_check, schema};

const PREFIX: &str = "himeko-";

impl Store {
    /// Writes a consistent copy, opens and checks it, and only then gives it
    /// its name. Afterwards the oldest copies beyond `keep` are removed.
    pub async fn back_up(&self, folder: PathBuf, stamp: String, keep: usize) -> Result<PathBuf> {
        self.call(move |connection| {
            std::fs::create_dir_all(&folder)?;
            let unfinished = folder.join(format!("{PREFIX}{stamp}.partial"));
            {
                let mut copy = Connection::open(&unfinished)?;
                Backup::new(connection, &mut copy)?.step(-1)?;
                // A copy is one file, without a log beside it.
                copy.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))?;
            }
            verify(&unfinished)?;
            let finished = folder.join(format!("{PREFIX}{stamp}.db"));
            std::fs::rename(&unfinished, &finished)?;
            prune(&folder, keep.max(1))?;
            Ok(finished)
        })
        .await
    }
}

/// Whether a copy could replace the database.
pub(crate) fn verify(path: &Path) -> Result<()> {
    let copy = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if schema::check_version(&copy)? != schema::MIGRATIONS.len() {
        return Err(Error::Damaged("the copy has another schema".into()));
    }
    quick_check(&copy)
}

/// Touches only files that this module named.
fn prune(folder: &Path, keep: usize) -> Result<()> {
    let mut copies: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            name.starts_with(PREFIX) && name.ends_with(".db")
        })
        .collect();
    copies.sort();
    for old in copies.iter().rev().skip(keep) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_copy_restores_and_old_ones_go() {
        let folder = tempfile::tempdir().unwrap();
        let backups = folder.path().join("backups");
        let store = Store::open(&folder.path().join("himeko.db")).await.unwrap();
        store.set_word("ko".into(), "không".into()).await.unwrap();
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::write(backups.join("notes.db"), "mine").unwrap();
        let mut last = PathBuf::new();
        for stamp in ["20260101-000000", "20260102-000000", "20260103-000000"] {
            last = store
                .back_up(backups.clone(), stamp.into(), 2)
                .await
                .unwrap();
        }
        let mut names: Vec<_> = std::fs::read_dir(&backups)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "himeko-20260102-000000.db",
                "himeko-20260103-000000.db",
                "notes.db"
            ]
        );
        let restored = Store::open(&last).await.unwrap();
        assert_eq!(
            restored.words().await.unwrap(),
            [("ko".into(), "không".into())]
        );
    }

    #[test]
    fn a_damaged_copy_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("x.db");
        std::fs::write(&path, vec![7_u8; 4096]).unwrap();
        assert!(verify(&path).is_err());
    }
}
