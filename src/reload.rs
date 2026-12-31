//! Applying a changed configuration while the bot runs.

use himeko_core::settings::Locale;

use crate::app::App;
use crate::config::{self, Config};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Config(#[from] config::Error),
    #[error("{0}")]
    Store(#[from] himeko_store::Error),
}

/// Everything is read and checked first, and only then put in place.
pub async fn reload(app: &App, locale: Locale) -> Result<String, Error> {
    let _one_at_a_time = app.changing.lock().await;
    let old = app.config.get();
    let mut new = Config::load(&app.config_path)?;
    let (changed, waiting) = compare(&old, &mut new);

    let rules = app.store.rules().await?;
    let modes = app.store.modes().await?;
    let (dictionary, _) = himeko_core::text::dictionary::Dictionary::new(app.store.words().await?);

    app.policy.set(himeko_core::policy::Policy::new(
        new.bot.owner_id,
        rules,
        modes,
    ));
    app.dictionary.set(dictionary);
    app.config.set(new);

    let list = |names: &[&str]| {
        if names.is_empty() {
            "—".to_owned()
        } else {
            names.join(", ")
        }
    };
    let (changed, waiting) = (list(&changed), list(&waiting));
    Ok(match locale {
        Locale::Vi => {
            format!("Đã nạp lại: quyền, từ điển\nĐã đổi: {changed}\nCần khởi động lại: {waiting}")
        }
        Locale::En => {
            format!("Reloaded: rules, dictionary\nChanged: {changed}\nNeeds a restart: {waiting}")
        }
    })
}

/// What differs, and what only a restart can change. The latter keeps its old
/// value, so that the running state stays consistent.
fn compare(old: &Config, new: &mut Config) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut waiting = Vec::new();
    if old.bot.token != new.bot.token {
        waiting.push("bot.token");
        new.bot.token = old.bot.token.clone();
    }
    if old.bot.instances != new.bot.instances {
        waiting.push("bot.instances");
        new.bot.instances = old.bot.instances.clone();
    }
    if old.storage != new.storage {
        waiting.push("storage");
        new.storage = old.storage.clone();
    }
    if old.bulletin != new.bulletin {
        waiting.push("bulletin");
        new.bulletin = old.bulletin.clone();
    }
    let changed = [
        ("bot.owner_id", old.bot.owner_id != new.bot.owner_id),
        ("speech", old.speech != new.speech),
        ("intelligence", old.intelligence != new.intelligence),
        ("logging", old.logging != new.logging),
    ];
    (
        changed
            .into_iter()
            .filter(|(_, differs)| *differs)
            .map(|(name, _)| name)
            .collect(),
        waiting,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use himeko_store::Store;

    use super::*;
    use crate::app::Snapshot;

    const FILE: &str = "bot: {token: a.b.c, owner_id: 1}\n";

    #[tokio::test]
    async fn a_reload_applies_what_it_can_and_a_broken_file_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.yml");
        std::fs::write(&path, FILE).unwrap();
        let config = Arc::new(Snapshot::new(Config::load(&path).unwrap()));
        let app = App::new(config, path.clone(), Store::in_memory().await.unwrap())
            .await
            .unwrap();

        std::fs::write(
            &path,
            "bot: {token: x.y.z, owner_id: 2}\nspeech: {provider: edge}\n",
        )
        .unwrap();
        let report = reload(&app, Locale::En).await.unwrap();
        assert!(
            report.contains("Changed: bot.owner_id, speech")
                && report.contains("restart: bot.token"),
            "{report}"
        );
        assert!(!report.contains("x.y.z"));
        let again = reload(&app, Locale::Vi).await.unwrap();
        assert!(
            again.contains("Đã đổi: —") && again.contains("khởi động lại: bot.token"),
            "{again}"
        );
        assert_eq!(app.config.get().bot.token.expose(), "a.b.c");
        assert!(app.policy.get().is_owner(2) && !app.policy.get().is_owner(1));

        std::fs::write(&path, "bot: {token: broken, owner_id: 3}\n").unwrap();
        assert!(reload(&app, Locale::En).await.is_err());
        assert!(app.policy.get().is_owner(2));
        assert_eq!(app.config.get().bot.owner_id, 2);
    }
}
