//! What the bot believes after changes at the same time is what is stored.
use himeko_bot::app::{App, Snapshot};
use himeko_bot::config::Config;
use himeko_store::Store;
use std::path::PathBuf;
use std::sync::Arc;

async fn app() -> Arc<App> {
    let config = Config::parse("bot:\n  token: aaa.bbb.ccc\n  owner_id: 42\n").unwrap();
    let store = Store::in_memory().await.unwrap();
    Arc::new(
        App::new(Arc::new(Snapshot::new(config)), PathBuf::from("x"), store)
            .await
            .unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn two_changes_at_once() {
    let app = app().await;
    let mut stale = 0;
    for server in 1..=1000u64 {
        let tasks: Vec<_> = (0..2u64)
            .map(|n| {
                let app = app.clone();
                tokio::spawn(async move {
                    app.change_server(server, move |s| {
                        s.conversation.channels.insert(n + 1);
                    })
                    .await
                    .unwrap();
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap();
        }
        let stored: himeko_core::settings::ServerSettings =
            app.store.server_settings(server).await.unwrap();
        assert_eq!(
            stored.conversation.channels.len(),
            2,
            "the database lost one"
        );
        if app.server(server).await.unwrap().conversation.channels != stored.conversation.channels {
            stale += 1;
        }
    }
    println!("two managers at once: {stale}/1000 servers keep outdated settings");
    assert_eq!(stale, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_first_read_while_somebody_withdraws() {
    let app = app().await;
    let mut stale = 0;
    for user in 1..=1000u64 {
        app.change_user(user, |u| u.terms = 3).await.unwrap();
        app.forget_user(user).await; // as after a restart
        let a = app.clone();
        let b = app.clone();
        let read = tokio::spawn(async move {
            a.user(user).await.unwrap();
        });
        let withdraw = tokio::spawn(async move {
            b.change_user(user, |u| u.terms = 0).await.unwrap();
        });
        read.await.unwrap();
        withdraw.await.unwrap();
        if app.user(user).await.unwrap().terms != 0 {
            stale += 1;
        }
    }
    println!("withdrawn consent still believed: {stale}/1000");
    assert_eq!(stale, 0);
}
