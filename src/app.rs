//! What every part of the bot shares.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use himeko_core::policy::Policy;
use himeko_core::settings::{ServerSettings, UserSettings};
use himeko_core::text::dictionary::Dictionary;
use himeko_store::Store;
use serenity::all::{Cache, GuildId, ShardId, ShardManager};

use crate::bulletin::Desk;
use crate::config::Config;
use crate::confirm::Confirmations;
use crate::intelligence::Intelligence;
use crate::speech::provider::Synthesizer;
use crate::speech::rooms::Speech;

/// A value that is replaced as a whole. Whoever holds the old one keeps it.
#[derive(Debug, Default)]
pub struct Snapshot<T>(RwLock<Arc<T>>);

impl<T> Snapshot<T> {
    pub fn new(value: T) -> Self {
        Self(RwLock::new(Arc::new(value)))
    }

    pub fn get(&self) -> Arc<T> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, value: T) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(value);
    }
}

/// Settings that were read lately. The database stays the truth.
struct Recent<T> {
    known: Mutex<HashMap<u64, Arc<T>>>,
    /// Held from asking the database until its answer is kept. Otherwise a slow
    /// reader could put an old value over a newer one.
    turns: [tokio::sync::Mutex<()>; 32],
}

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self {
            known: Mutex::default(),
            turns: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
        }
    }
}

impl<T> Recent<T> {
    const LIMIT: usize = 5000;

    async fn turn(&self, id: u64) -> tokio::sync::MutexGuard<'_, ()> {
        // The lowest bits of Discord's numbers are nearly always the same.
        let place = (id ^ id >> 22) % self.turns.len() as u64;
        self.turns[place as usize].lock().await
    }

    fn get(&self, id: u64) -> Option<Arc<T>> {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()
    }

    fn set(&self, id: u64, value: T) -> Arc<T> {
        let value = Arc::new(value);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= Self::LIMIT {
            known.clear();
        }
        known.insert(id, Arc::clone(&value));
        value
    }

    async fn forget(&self, id: u64) {
        let _turn = self.turn(id).await;
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }
}

pub struct App {
    pub config: Arc<Snapshot<Config>>,
    pub config_path: PathBuf,
    pub store: Store,
    pub policy: Snapshot<Policy>,
    pub dictionary: Snapshot<Dictionary>,
    pub speech: Speech,
    pub intelligence: Intelligence,
    pub bulletin: Desk,
    pub confirmations: Confirmations,
    /// Wakes whoever closes boards when their times change.
    pub boards: tokio::sync::Notify,
    pub settling: tokio::sync::Mutex<()>,
    pub clicks: crate::boards::Clicks,
    pub web: reqwest::Client,
    pub started: Instant,
    /// Changes of rules, words and configuration happen one after another.
    pub changing: tokio::sync::Mutex<()>,
    pub(crate) shards: OnceLock<Arc<ShardManager>>,
    pub(crate) cache: OnceLock<Arc<Cache>>,
    servers: Recent<ServerSettings>,
    users: Recent<UserSettings>,
}

impl App {
    pub async fn new(
        config: Arc<Snapshot<Config>>,
        config_path: PathBuf,
        store: Store,
    ) -> Result<Self, himeko_store::Error> {
        let policy = Policy::new(
            config.get().bot.owner_id,
            store.rules().await?,
            store.modes().await?,
        );
        let (dictionary, _) = Dictionary::new(store.words().await?);
        let web = web_client(reqwest::redirect::Policy::limited(3));
        let synthesizer = Synthesizer::new(web.clone(), Arc::clone(&config));
        let speech = Speech::new(
            synthesizer,
            store.sanctions().await?,
            store.prefixes().await?,
        );
        let intelligence = Intelligence::new(Arc::clone(&config));
        Ok(Self {
            speech,
            intelligence,
            bulletin: Desk::default(),
            config,
            config_path,
            policy: Snapshot::new(policy),
            dictionary: Snapshot::new(dictionary),
            store,
            confirmations: Confirmations::default(),
            boards: tokio::sync::Notify::new(),
            settling: tokio::sync::Mutex::new(()),
            clicks: crate::boards::Clicks::default(),
            web,
            started: Instant::now(),
            changing: tokio::sync::Mutex::new(()),
            shards: OnceLock::new(),
            cache: OnceLock::new(),
            servers: Recent::default(),
            users: Recent::default(),
        })
    }

    /// Reads the rules again. Callers hold `changing`.
    pub async fn refresh_policy(&self) -> Result<(), himeko_store::Error> {
        let owner = self.config.get().bot.owner_id;
        self.policy.set(Policy::new(
            owner,
            self.store.rules().await?,
            self.store.modes().await?,
        ));
        Ok(())
    }

    /// Callers hold `changing`.
    pub async fn refresh_dictionary(&self) -> Result<usize, himeko_store::Error> {
        let words = self.store.words().await?;
        let count = words.len();
        self.dictionary.set(Dictionary::new(words).0);
        Ok(count)
    }

    pub async fn server(&self, id: u64) -> Result<Arc<ServerSettings>, himeko_store::Error> {
        if let Some(known) = self.servers.get(id) {
            return Ok(known);
        }
        let _turn = self.servers.turn(id).await;
        match self.servers.get(id) {
            Some(known) => Ok(known),
            None => Ok(self.servers.set(id, self.store.server_settings(id).await?)),
        }
    }

    pub async fn change_server(
        &self,
        id: u64,
        change: impl FnOnce(&mut ServerSettings) + Send + 'static,
    ) -> Result<Arc<ServerSettings>, himeko_store::Error> {
        let _turn = self.servers.turn(id).await;
        Ok(self
            .servers
            .set(id, self.store.change_server(id, change).await?))
    }

    pub async fn user(&self, id: u64) -> Result<Arc<UserSettings>, himeko_store::Error> {
        if let Some(known) = self.users.get(id) {
            return Ok(known);
        }
        let _turn = self.users.turn(id).await;
        match self.users.get(id) {
            Some(known) => Ok(known),
            None => Ok(self.users.set(id, self.store.user_settings(id).await?)),
        }
    }

    pub async fn change_user(
        &self,
        id: u64,
        change: impl FnOnce(&mut UserSettings) + Send + 'static,
    ) -> Result<Arc<UserSettings>, himeko_store::Error> {
        let _turn = self.users.turn(id).await;
        Ok(self
            .users
            .set(id, self.store.change_user(id, change).await?))
    }

    /// After the database forgot it.
    pub async fn forget_server(&self, id: u64) {
        self.servers.forget(id).await;
    }

    /// After the database forgot them.
    pub async fn forget_user(&self, id: u64) {
        self.users.forget(id).await;
    }

    pub fn guilds(&self) -> Vec<GuildId> {
        self.cache
            .get()
            .map(|cache| cache.guilds())
            .unwrap_or_default()
    }

    /// The last measured gateway heartbeat of a shard.
    pub async fn heartbeat(&self, shard: ShardId) -> Option<Duration> {
        self.shards.get()?.runners.lock().await.get(&shard)?.latency
    }
}

/// Honest about who is asking, and never waits for long.
pub fn web_client(redirects: reqwest::redirect::Policy) -> reqwest::Client {
    crate::ensure_crypto_provider();
    reqwest::Client::builder()
        .user_agent(concat!(
            "HimekoBot/",
            env!("CARGO_PKG_VERSION"),
            " (+",
            env!("CARGO_PKG_REPOSITORY"),
            ")"
        ))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(4)
        .redirect(redirects)
        .build()
        .unwrap_or_default()
}

/// Unix seconds.
pub fn now() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
}
