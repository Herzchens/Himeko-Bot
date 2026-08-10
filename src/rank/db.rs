use atomic_write_file::AtomicWriteFile;
use dashmap::{mapref::entry::Entry, DashMap};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use tokio::sync::{Mutex, OwnedMutexGuard, RwLock};

const DATABASE_VERSION: u8 = 2;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RankDatabase {
    pub version: u8,
    pub guilds: HashMap<String, GuildRankData>,
}

impl Default for RankDatabase {
    fn default() -> Self {
        Self {
            version: DATABASE_VERSION,
            guilds: HashMap::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct GuildRankData {
    pub initialized: bool,
    pub settings: RankSettings,
    pub users: HashMap<String, RankUserData>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RankSettings {
    pub autorename: bool,
}

impl Default for RankSettings {
    fn default() -> Self {
        Self { autorename: true }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RankUserData {
    pub level: u8,
    pub original_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRankDatabase {
    #[serde(rename = "initialized")]
    _initialized: bool,
    #[serde(default)]
    settings: RankSettings,
    #[serde(default)]
    users: HashMap<String, LegacyRankUserData>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRankUserData {
    level: u8,
    original_name: String,
}

fn parse_canonical_id(kind: &str, raw: &str) -> anyhow::Result<u64> {
    let parsed = raw
        .parse::<u64>()
        .map_err(|_| anyhow::anyhow!("invalid {kind} id in rank database: {raw}"))?;
    if parsed == 0 || parsed.to_string() != raw {
        anyhow::bail!("non-canonical {kind} id in rank database: {raw}");
    }
    Ok(parsed)
}

fn atomic_write_bytes(path: &Path, content: &[u8]) -> anyhow::Result<()> {
    let mut file = AtomicWriteFile::options().open(path)?;
    file.write_all(content)?;
    file.commit()?;
    Ok(())
}

fn legacy_backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".v1.bak");
    PathBuf::from(backup)
}

impl LegacyRankDatabase {
    fn validate(&self) -> anyhow::Result<()> {
        for (user_id, user) in &self.users {
            parse_canonical_id("legacy user", user_id)?;
            if user.level == 0 {
                anyhow::bail!("legacy rank user {user_id} has invalid level 0");
            }
        }
        Ok(())
    }
}

impl RankDatabase {
    fn decode_versioned(value: serde_yaml::Value, path: &Path) -> anyhow::Result<Self> {
        let db: RankDatabase = serde_yaml::from_value(value).map_err(|error| {
            anyhow::anyhow!(
                "failed to decode rank database '{}': {error}",
                path.display()
            )
        })?;
        if db.version != DATABASE_VERSION {
            anyhow::bail!("unsupported rank database version: {}", db.version);
        }
        db.validate_shape()?;
        Ok(db)
    }

    fn validate_shape(&self) -> anyhow::Result<()> {
        for (guild_id, guild) in &self.guilds {
            parse_canonical_id("guild", guild_id)?;
            for (user_id, user) in &guild.users {
                parse_canonical_id("user", user_id)?;
                if user.level == 0 {
                    anyhow::bail!("rank user {user_id} in guild {guild_id} has invalid level 0");
                }
            }
        }
        Ok(())
    }

    fn verify_saved(path: &Path, expected: &Self) -> anyhow::Result<()> {
        let raw = std::fs::read_to_string(path)?;
        let value: serde_yaml::Value = serde_yaml::from_str(&raw)?;
        let verified = Self::decode_versioned(value, path)?;
        if &verified != expected {
            anyhow::bail!("rank database round-trip verification failed");
        }
        Ok(())
    }

    pub fn load(path: impl AsRef<Path>, legacy_guild_id: u64) -> anyhow::Result<Self> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self::default());
        }

        let raw = std::fs::read_to_string(path).map_err(|error| {
            anyhow::anyhow!("failed to read rank database '{}': {error}", path.display())
        })?;
        let value: serde_yaml::Value = serde_yaml::from_str(&raw).map_err(|error| {
            anyhow::anyhow!(
                "failed to parse rank database '{}': {error}",
                path.display()
            )
        })?;

        if value.get("version").is_some() {
            return Self::decode_versioned(value, path);
        }

        if legacy_guild_id == 0 {
            anyhow::bail!(
                "legacy rank database requires non-zero rank.guild_id; refusing destructive migration"
            );
        }

        let legacy: LegacyRankDatabase = serde_yaml::from_str(&raw).map_err(|error| {
            anyhow::anyhow!(
                "failed to decode legacy rank database '{}': {error}",
                path.display()
            )
        })?;
        legacy.validate()?;

        let users = legacy
            .users
            .into_iter()
            .map(|(user_id, user)| {
                (
                    user_id,
                    RankUserData {
                        level: user.level,
                        original_name: Some(user.original_name),
                    },
                )
            })
            .collect();

        let mut migrated = RankDatabase::default();
        migrated.guilds.insert(
            legacy_guild_id.to_string(),
            GuildRankData {
                initialized: false,
                settings: legacy.settings,
                users,
            },
        );

        let backup = legacy_backup_path(path);
        if backup.exists() {
            let existing = std::fs::read(&backup).map_err(|error| {
                anyhow::anyhow!(
                    "failed to read existing rank migration backup '{}': {error}",
                    backup.display()
                )
            })?;
            if existing.as_slice() != raw.as_bytes() {
                anyhow::bail!(
                    "existing rank migration backup '{}' does not match the legacy database; refusing migration",
                    backup.display()
                );
            }
        } else {
            atomic_write_bytes(&backup, raw.as_bytes()).map_err(|error| {
                anyhow::anyhow!(
                    "failed to create rank migration backup '{}': {error}",
                    backup.display()
                )
            })?;
        }

        migrated.save(path)?;
        if let Err(error) = Self::verify_saved(path, &migrated) {
            if let Err(restore_error) = atomic_write_bytes(path, raw.as_bytes()) {
                anyhow::bail!(
                    "rank migration verification failed: {error}; restoring the legacy database also failed: {restore_error}"
                );
            }
            anyhow::bail!(
                "rank migration verification failed and the original legacy database was restored: {error}"
            );
        }
        Ok(migrated)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> anyhow::Result<()> {
        self.validate_shape()?;
        let content = serde_yaml::to_string(self)?;
        atomic_write_bytes(path.as_ref(), content.as_bytes())
    }

    pub fn guild(&self, guild_id: u64) -> Option<&GuildRankData> {
        self.guilds.get(&guild_id.to_string())
    }
}

pub struct RankStore {
    database: RwLock<RankDatabase>,
    path: PathBuf,
    persist_lock: Mutex<()>,
    guild_locks: DashMap<u64, Weak<Mutex<()>>>,
}

impl RankStore {
    pub fn open(path: impl Into<PathBuf>, legacy_guild_id: u64) -> anyhow::Result<Self> {
        let path = path.into();
        let database = RankDatabase::load(&path, legacy_guild_id)?;
        Ok(Self {
            database: RwLock::new(database),
            path,
            persist_lock: Mutex::new(()),
            guild_locks: DashMap::new(),
        })
    }

    pub async fn guild_snapshot(&self, guild_id: u64) -> GuildRankData {
        self.database
            .read()
            .await
            .guild(guild_id)
            .cloned()
            .unwrap_or_default()
    }

    pub async fn all_snapshot(&self) -> RankDatabase {
        self.database.read().await.clone()
    }

    pub async fn operation_guard(&self, guild_id: u64) -> OwnedMutexGuard<()> {
        self.guild_locks.retain(|_, weak| weak.strong_count() > 0);
        let lock = match self.guild_locks.entry(guild_id) {
            Entry::Occupied(mut entry) => {
                if let Some(lock) = entry.get().upgrade() {
                    lock
                } else {
                    let lock = Arc::new(Mutex::new(()));
                    entry.insert(Arc::downgrade(&lock));
                    lock
                }
            }
            Entry::Vacant(entry) => {
                let lock = Arc::new(Mutex::new(()));
                entry.insert(Arc::downgrade(&lock));
                lock
            }
        };
        lock.lock_owned().await
    }

    pub fn clear_runtime_guild(&self, guild_id: u64) {
        let Entry::Occupied(entry) = self.guild_locks.entry(guild_id) else {
            return;
        };
        if entry.get().strong_count() != 0 {
            return;
        }
        entry.remove();
    }

    pub async fn replace_guild(
        &self,
        guild_id: u64,
        new_state: GuildRankData,
    ) -> anyhow::Result<()> {
        let _persist = self.persist_lock.lock().await;
        let mut snapshot = self.database.read().await.clone();
        snapshot.guilds.insert(guild_id.to_string(), new_state);

        let path = self.path.clone();
        let snapshot_for_disk = snapshot.clone();
        tokio::task::spawn_blocking(move || snapshot_for_disk.save(path)).await??;

        *self.database.write().await = snapshot;
        Ok(())
    }

    pub async fn mark_uninitialized(&self, guild_id: u64) -> anyhow::Result<()> {
        let _operation = self.operation_guard(guild_id).await;
        let mut guild = self.guild_snapshot(guild_id).await;
        if guild.initialized {
            guild.initialized = false;
            self.replace_guild(guild_id, guild).await?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn runtime_lock_count(&self) -> usize {
        self.guild_locks.len()
    }

    #[cfg(test)]
    fn runtime_lock_identity(&self, guild_id: u64) -> Option<usize> {
        self.guild_locks
            .get(&guild_id)
            .map(|entry| entry.value().as_ptr() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn test_path(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock must be valid")
            .as_nanos();
        std::env::temp_dir().join(format!("himeko-{name}-{unique}.yml"))
    }

    #[test]
    fn corrupt_database_is_an_error_and_is_not_rewritten() {
        let path = test_path("corrupt");
        let original = "users: [not: valid";
        std::fs::write(&path, original).unwrap();
        assert!(RankDatabase::load(&path, 1).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn versioned_database_rejects_unknown_fields_and_noncanonical_ids() {
        let typo_path = test_path("versioned-typo");
        let typo = "version: 2\nguils: {}\n";
        std::fs::write(&typo_path, typo).unwrap();
        assert!(RankDatabase::load(&typo_path, 0).is_err());
        assert_eq!(std::fs::read_to_string(&typo_path).unwrap(), typo);

        let id_path = test_path("versioned-id");
        let noncanonical = concat!(
            "version: 2\n",
            "guilds:\n",
            "  '001':\n",
            "    initialized: true\n",
            "    settings:\n",
            "      autorename: true\n",
            "    users: {}\n"
        );
        std::fs::write(&id_path, noncanonical).unwrap();
        assert!(RankDatabase::load(&id_path, 0).is_err());
        assert_eq!(std::fs::read_to_string(&id_path).unwrap(), noncanonical);

        let _ = std::fs::remove_file(typo_path);
        let _ = std::fs::remove_file(id_path);
    }

    #[test]
    fn versioned_database_rejects_unknown_user_fields_without_rewrite() {
        let path = test_path("versioned-user-typo");
        let original = concat!(
            "version: 2\n",
            "guilds:\n",
            "  '10':\n",
            "    initialized: true\n",
            "    settings:\n",
            "      autorename: true\n",
            "    users:\n",
            "      '42':\n",
            "        level: 2\n",
            "        original_nam: Alice\n"
        );
        std::fs::write(&path, original).unwrap();
        assert!(RankDatabase::load(&path, 0).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn legacy_database_migrates_uninitialized_with_exact_backup() {
        let path = test_path("migration");
        let original = concat!(
            "initialized: true\n",
            "settings:\n",
            "  autorename: false\n",
            "users:\n",
            "  '42':\n",
            "    level: 3\n",
            "    original_name: Alice\n"
        );
        std::fs::write(&path, original).unwrap();
        let db = RankDatabase::load(&path, 100).unwrap();
        assert_eq!(db.version, DATABASE_VERSION);
        assert_eq!(db.guilds.len(), 1);
        assert!(!db.guild(100).unwrap().initialized);
        assert_eq!(db.guild(100).unwrap().users["42"].level, 3);
        assert!(db.guild(200).is_none());
        let backup = legacy_backup_path(&path);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(backup);
    }

    #[test]
    fn legacy_database_missing_required_initialized_is_rejected_without_rewrite() {
        let path = test_path("legacy-missing-initialized");
        let original = "users: {}\n";
        std::fs::write(&path, original).unwrap();
        assert!(RankDatabase::load(&path, 100).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(!legacy_backup_path(&path).exists());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn legacy_database_without_guild_id_is_rejected_without_rewrite() {
        let path = test_path("migration-no-guild");
        let original = "initialized: false\nusers: {}\n";
        std::fs::write(&path, original).unwrap();
        assert!(RankDatabase::load(&path, 0).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(!legacy_backup_path(&path).exists());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mismatched_existing_legacy_backup_blocks_migration() {
        let path = test_path("migration-backup-mismatch");
        let original = "initialized: false\nusers: {}\n";
        std::fs::write(&path, original).unwrap();
        let backup = legacy_backup_path(&path);
        std::fs::write(&backup, "different").unwrap();
        assert!(RankDatabase::load(&path, 100).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "different");
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(backup);
    }

    #[tokio::test]
    async fn same_user_is_isolated_between_guilds() {
        let path = test_path("isolation");
        let store = RankStore::open(&path, 0).unwrap();
        let mut a = GuildRankData::default();
        a.users.insert(
            "42".into(),
            RankUserData {
                level: 1,
                original_name: Some("Alice-A".into()),
            },
        );
        store.replace_guild(10, a).await.unwrap();

        let mut b = GuildRankData::default();
        b.users.insert(
            "42".into(),
            RankUserData {
                level: 5,
                original_name: Some("Alice-B".into()),
            },
        );
        store.replace_guild(20, b).await.unwrap();

        assert_eq!(store.guild_snapshot(10).await.users["42"].level, 1);
        assert_eq!(store.guild_snapshot(20).await.users["42"].level, 5);
        assert_eq!(
            store.guild_snapshot(10).await.users["42"]
                .original_name
                .as_deref(),
            Some("Alice-A")
        );
        assert_eq!(
            store.guild_snapshot(20).await.users["42"]
                .original_name
                .as_deref(),
            Some("Alice-B")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_persistence_never_exposes_uncommitted_memory_state() {
        let missing_parent = test_path("missing-parent");
        let store = RankStore::open(missing_parent.join("database.yml"), 0).unwrap();
        let mut guild = GuildRankData::default();
        guild.users.insert(
            "7".into(),
            RankUserData {
                level: 2,
                original_name: None,
            },
        );
        assert!(store.replace_guild(10, guild).await.is_err());
        assert!(store.guild_snapshot(10).await.users.is_empty());
    }

    #[tokio::test]
    async fn operation_locks_are_independent_and_not_strongly_retained() {
        let path = test_path("locks");
        let store = RankStore::open(&path, 0).unwrap();
        let a = store.operation_guard(1).await;
        let b = tokio::time::timeout(Duration::from_secs(5), store.operation_guard(2))
            .await
            .expect("guild B must not wait on guild A operation lock");
        assert_eq!(store.runtime_lock_count(), 2);
        drop(b);
        drop(a);

        let _replacement = store.operation_guard(3).await;
        assert_eq!(store.runtime_lock_count(), 1);
    }

    #[tokio::test]
    async fn clearing_runtime_state_never_replaces_a_live_guild_lock() {
        let path = test_path("live-lock");
        let store = RankStore::open(&path, 0).unwrap();
        let guard = store.operation_guard(10).await;
        let identity = store
            .runtime_lock_identity(10)
            .expect("live operation lock must be registered");

        store.clear_runtime_guild(10);
        assert_eq!(store.runtime_lock_identity(10), Some(identity));

        drop(guard);
        store.clear_runtime_guild(10);
        assert_eq!(store.runtime_lock_identity(10), None);
    }
}
