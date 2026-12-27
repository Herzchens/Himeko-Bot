//! What the bot owner can see about the running process.

use std::fmt::Write as _;

use serenity::all::ShardId;

use crate::app::App;

pub async fn report(app: &App, shard: ShardId) -> Result<String, himeko_store::Error> {
    let started = std::time::Instant::now();
    app.store.check().await?;
    let checked = started.elapsed().as_millis();
    let up = app.started.elapsed().as_secs();
    let config = app.config.get();
    let usage = app.store.usage_of_all(crate::app::now() / 86_400).await?;
    let heartbeat = app.heartbeat(shard).await.map_or_else(
        || "n/a".to_owned(),
        |time| format!("{} ms", time.as_millis()),
    );
    let mut text = format!(
        "Himeko {} · up {}d {}h {}m\n",
        crate::commands::version(),
        up / 86_400,
        up % 86_400 / 3600,
        up % 3600 / 60
    );
    let process = process();
    let _ = writeln!(
        text,
        "Memory {} · threads {} · CPU time {}",
        process.0, process.1, process.2
    );
    let shards = match app.shards.get() {
        Some(manager) => manager.runners.lock().await.len(),
        None => 0,
    };
    let _ = writeln!(text, "Gateway: {shards} shard(s), heartbeat {heartbeat}");
    let _ = writeln!(text, "Database: ok, checked in {checked} ms");
    let _ = writeln!(
        text,
        "Rules {} · words {}",
        app.policy.get().rules().len(),
        app.dictionary.get().len()
    );
    let speech = &app.speech;
    let wait = waits(&speech.health);
    let load = std::sync::atomic::Ordering::Relaxed;
    let _ = writeln!(
        text,
        "Speech: {:?} · {} channel(s) · {} read, {} failed · first sound {wait}",
        speech.synthesizer.provider(),
        speech.rooms().len(),
        speech.health.played.load(load),
        speech.health.failed.load(load),
    );
    let missing: Vec<String> = app
        .config
        .get()
        .bot
        .helpers()
        .filter(|(account, _)| speech.context(*account).is_none())
        .map(|(account, _)| account.to_string())
        .collect();
    if !missing.is_empty() {
        let _ = writeln!(text, "Instances not connected: {}", missing.join(", "));
    }
    if let Some((at, error)) = speech.synthesizer.last_error() {
        let _ = writeln!(text, "Last speech error <t:{at}:R>: {error}");
    }
    let ai = &config.intelligence;
    let _ = writeln!(
        text,
        "Intelligence: {} · {}/{} requests, {} units today · {} answered, {} failed · answer {}",
        if ai.enabled { "on" } else { "off" },
        usage.requests,
        match ai.daily_total {
            0 => "no limit".to_owned(),
            limit => limit.to_string(),
        },
        usage.units,
        app.intelligence.health.played.load(load),
        app.intelligence.health.failed.load(load),
        waits(&app.intelligence.health),
    );
    for line in app.intelligence.providers() {
        let _ = writeln!(text, "{}", crate::call::shorten(&line, 160));
    }
    if let Some((at, error)) = app.intelligence.last_error() {
        let _ = writeln!(text, "Last AI error <t:{at}:R>: {error}");
    }
    let (working, failing) = app.bulletin.health();
    let times = app
        .store
        .delivery_times(crate::app::now() - 7 * 86_400)
        .await?;
    let _ = writeln!(
        text,
        "Bulletin: {} · {working} source(s) ok, failing: {} · {}",
        if config.bulletin.enabled { "on" } else { "off" },
        if failing.is_empty() {
            "none".to_owned()
        } else {
            crate::call::shorten(&failing.join(", "), 300)
        },
        crate::bulletin::delivery::latency(&times),
    );
    let log = crate::logging::state();
    let _ = write!(text, "Log webhook: {} sent, {} dropped", log.0, log.1);
    Ok(text)
}

fn waits(health: &crate::speech::session::Health) -> String {
    health.percentiles().map_or_else(
        || "n/a".to_owned(),
        |(middle, high)| format!("P50 {middle} ms, P95 {high} ms"),
    )
}

/// Memory, threads and processor time of this process, as far as Linux tells.
fn process() -> (String, String, String) {
    let missing = || "n/a".to_owned();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map_or_else(missing, |value| value.trim().to_owned())
    };
    let processor = std::fs::read_to_string("/proc/self/schedstat")
        .ok()
        .and_then(|text| text.split(' ').next()?.parse::<u64>().ok())
        .map_or_else(missing, |nanos| format!("{} s", nanos / 1_000_000_000));
    (field("VmRSS:"), field("Threads:"), processor)
}
