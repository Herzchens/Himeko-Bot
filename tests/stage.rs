//! Runs the whole bot against a stand-in for Discord on this computer.
//!
//! `HIMEKO_STAGE=http://127.0.0.1:8190 HIMEKO_STAGE_CONFIG=config.yml
//! cargo test --test stage -- --ignored --nocapture`

use std::path::PathBuf;
use std::sync::Arc;

use himeko_bot::app::{App, Snapshot};
use himeko_bot::config::Config;
use himeko_bot::{ensure_crypto_provider, gateway, logging};
use himeko_store::Store;
use serenity::http::HttpBuilder;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs until it is stopped and needs a stand-in for Discord"]
async fn stage() {
    let discord = std::env::var("HIMEKO_STAGE").expect("HIMEKO_STAGE");
    assert!(
        discord.starts_with("http://127.0.0.1:"),
        "only this computer"
    );
    let path = PathBuf::from(std::env::var("HIMEKO_STAGE_CONFIG").expect("HIMEKO_STAGE_CONFIG"));
    let config = Config::load(&path).expect("a valid configuration");
    ensure_crypto_provider();
    let config = Arc::new(Snapshot::new(config));
    logging::start(Arc::clone(&config));
    let token = config.get().bot.token.clone();
    let store = Store::open(&config.get().storage.database).await.unwrap();
    let app = Arc::new(App::new(config, path, store).await.unwrap());
    let http = HttpBuilder::new(token.expose())
        .proxy(discord)
        .ratelimiter_disabled(true)
        .build();
    gateway::run_with(app, http).await.unwrap();
}
