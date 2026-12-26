//! Game news: every source is watched on its own, so that a slow one never
//! delays another, and what is new goes out at once.

pub mod delivery;
pub mod sources;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use himeko_core::bulletin;
use himeko_store::{Found, News};
use jiff::civil::time;
use jiff::{Timestamp, ToSpan as _};
use reqwest::StatusCode;
use reqwest::header::{
    CACHE_CONTROL, ETAG, HeaderMap, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, RETRY_AFTER,
};
use serde::{Deserialize, Serialize};

use crate::app::{App, now};
use sources::Source;

/// The largest page known has half a megabyte.
const LIMIT: usize = 4 << 20;
/// News older than this are kept for looking up, but not sent.
const FRESH: i64 = 3 * 86_400;
const KEEP: i64 = 180 * 86_400;

/// How a source is doing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    etag: Option<String>,
    modified: Option<String>,
    /// When it published lately, to learn its usual time.
    published: Vec<i64>,
    known: Vec<i64>,
    /// The last answer that could be read.
    pub succeeded: Option<i64>,
    pub failures: u32,
    pub error: Option<String>,
    pub next: i64,
}

/// What the running bot knows besides the database.
#[derive(Default)]
pub struct Desk {
    pub outgoing: tokio::sync::Notify,
    states: Mutex<HashMap<&'static str, State>>,
    seen: Mutex<HashMap<u64, Place>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub server: u64,
    pub channel: u64,
    at: i64,
}

impl Desk {
    /// Somebody wrote here just now. Only where and when is kept, for a while.
    pub fn saw(&self, user: u64, server: u64, channel: u64, now: i64) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= 5000 {
            seen.retain(|_, place| now - place.at < Self::ACTIVE);
        }
        if seen.len() < 5000 || seen.contains_key(&user) {
            seen.insert(
                user,
                Place {
                    server,
                    channel,
                    at: now,
                },
            );
        }
    }

    const ACTIVE: i64 = 600;

    /// Where somebody is talking at the moment.
    pub fn active(&self, user: u64, now: i64) -> Option<Place> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(&user)
            .copied()
            .filter(|place| now - place.at < Self::ACTIVE)
    }

    pub fn state(&self, source: &str) -> Option<State> {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(source)
            .cloned()
    }

    /// How many sources answered last time, and which did not.
    pub fn health(&self) -> (usize, Vec<&'static str>) {
        let states = self.states.lock().unwrap_or_else(PoisonError::into_inner);
        let mut failing: Vec<_> = states
            .iter()
            .filter(|(_, state)| state.failures > 0)
            .map(|(name, _)| *name)
            .collect();
        failing.sort_unstable();
        (states.len() - failing.len(), failing)
    }

    fn set(&self, source: &'static str, state: State) {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(source, state);
    }
}

/// The next nine o'clock in the morning in Vietnam.
fn next_digest(now: i64) -> i64 {
    let zone = crate::time::zone("Asia/Ho_Chi_Minh").unwrap_or(jiff::tz::TimeZone::UTC);
    let next = Timestamp::from_second(now).ok().and_then(|at| {
        let local = at.to_zoned_datetime(zone.clone()).datetime();
        let today = local.date().to_datetime(time(9, 0, 0, 0));
        let next = if local < today {
            today
        } else {
            today.checked_add(1.day()).ok()?
        };
        zone.to_ambiguous_timestamp(next).compatible().ok()
    });
    next.map_or(now + 86_400, Timestamp::as_second)
}

pub fn start(app: &Arc<App>, context: serenity::all::Context) {
    let config = app.config.get();
    if !config.bulletin.enabled {
        return;
    }
    let active = sources::SOURCES.iter().filter(|source| {
        !config
            .bulletin
            .without
            .iter()
            .any(|name| name == source.name)
    });
    for (at, source) in active.enumerate() {
        let app = Arc::clone(app);
        tokio::spawn(async move {
            // The first requests do not all start at the same moment.
            tokio::time::sleep(Duration::from_millis(250 * at as u64)).await;
            watch(&app, source).await;
        });
    }
    tokio::spawn(delivery::watch(Arc::clone(app), context));
    let app = Arc::clone(app);
    tokio::spawn(async move {
        loop {
            if let Err(error) = app.store.forget_old_news(now() - KEEP).await {
                tracing::warn!(%error, "cannot remove old news");
            }
            tokio::time::sleep(Duration::from_secs(86_400)).await;
        }
    });
}

async fn watch(app: &App, source: &'static Source) {
    let mut state = match app.store.source(source.name.into()).await {
        Ok(state) => state
            .and_then(|state| serde_json::from_str(&state).ok())
            .unwrap_or_default(),
        Err(error) => {
            tracing::error!(source = source.name, %error, "cannot read what is known about a source");
            State::default()
        }
    };
    // After a restart a refusal is still respected.
    if state.failures > 0 && state.next > now() {
        app.bulletin.set(source.name, state.clone());
        sleep(state.next - now()).await;
    }
    loop {
        match look(app, source, &mut state).await {
            Ok(news) if news.queued > 0 => app.bulletin.outgoing.notify_one(),
            Ok(_) => {}
            Err(error) => {
                tracing::error!(source = source.name, %error, "cannot store news");
                state.next = now() + 60;
            }
        }
        app.bulletin.set(source.name, state.clone());
        // Two bots with one schedule would always ask together.
        let spread = rand::random_range(0..=(source.fastest / 10));
        sleep(state.next - now() + spread).await;
    }
}

async fn sleep(seconds: i64) {
    tokio::time::sleep(Duration::from_secs(
        u64::try_from(seconds.max(1)).unwrap_or(1),
    ))
    .await;
}

enum Answer {
    Same { rest: i64 },
    Page { body: String, headers: HeaderMap },
}

struct Trouble {
    text: String,
    /// The source said how long to stay away, or does not want us at all.
    rest: Option<i64>,
}

impl From<String> for Trouble {
    fn from(text: String) -> Self {
        Self { text, rest: None }
    }
}

fn header(headers: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_owned)
}

/// How long an answer may be kept, according to the source.
fn max_age(headers: &HeaderMap) -> i64 {
    header(headers, CACHE_CONTROL)
        .and_then(|value| {
            value
                .split(',')
                .find_map(|part| part.trim().strip_prefix("max-age=")?.parse().ok())
        })
        .unwrap_or(0)
        .clamp(0, 3600)
}

async fn fetch(web: &reqwest::Client, source: &Source, state: &State) -> Result<Answer, Trouble> {
    let mut request = web.get(source.url);
    if let Some(etag) = &state.etag {
        request = request.header(IF_NONE_MATCH, etag);
    } else if let Some(modified) = &state.modified {
        request = request.header(IF_MODIFIED_SINCE, modified);
    }
    let mut answer = request
        .send()
        .await
        .map_err(|error| error.without_url().to_string())?;
    let headers = answer.headers().clone();
    match answer.status() {
        StatusCode::NOT_MODIFIED => Ok(Answer::Same {
            rest: max_age(&headers),
        }),
        status if status.is_success() => {
            let body = crate::web::body(&mut answer, LIMIT)
                .await
                .map_err(|error| error.to_string())?;
            Ok(Answer::Page {
                body: String::from_utf8_lossy(&body).into_owned(),
                headers,
            })
        }
        status => {
            let asked = header(&headers, RETRY_AFTER).and_then(|value| value.parse::<i64>().ok());
            let rest = match status {
                StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::GONE
                | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => Some(6 * 3600),
                _ => asked,
            };
            Err(Trouble {
                text: format!("HTTP {}", status.as_u16()),
                rest: rest.map(|rest| rest.clamp(1, 86_400)),
            })
        }
    }
}

async fn look(
    app: &App,
    source: &'static Source,
    state: &mut State,
) -> Result<News, himeko_store::Error> {
    let first = state.succeeded.is_none();
    let answer = fetch(&app.web, source, state).await;
    let at = now();
    let read = match answer {
        Ok(Answer::Same { rest }) => {
            succeed(source, state, at, rest);
            app.store
                .remember_source(source.name.into(), json(state)?)
                .await?;
            return Ok(News::default());
        }
        Ok(Answer::Page { body, headers }) => sources::read(source, &body)
            .map(|page| (page, headers))
            .map_err(Trouble::from),
        Err(trouble) => Err(trouble),
    };
    let (page, headers) = match read {
        Ok(read) => read,
        Err(trouble) => {
            fail(source, state, at, trouble);
            app.store
                .remember_source(source.name.into(), json(state)?)
                .await?;
            return Ok(News::default());
        }
    };
    state.etag = header(&headers, ETAG);
    state.modified = header(&headers, LAST_MODIFIED);
    state.known = page.known;
    let mut published: Vec<i64> = page
        .items
        .iter()
        .filter_map(|item| item.published)
        .chain(state.published.iter().copied())
        .filter(|published| *published <= at)
        .collect();
    published.sort_unstable_by(|a, b| b.cmp(a));
    published.dedup();
    published.truncate(20);
    // The same entry twice with different texts would look changed every time.
    let mut items = page.items;
    let mut known = std::collections::HashSet::new();
    items.retain(|item| known.insert(item.identity.clone()));
    state.published = published;
    succeed(source, state, at, max_age(&headers));
    let found = Found {
        source: source.name.into(),
        state: json(state)?,
        items,
        complete: page.complete,
        since: (!first).then_some(at - FRESH),
        now: at,
        digest: next_digest(at),
    };
    let news = app.store.record_news(found).await?;
    if news != News::default() && !first {
        tracing::info!(
            source = source.name,
            new = news.new,
            changed = news.changed,
            queued = news.queued,
            "news"
        );
    }
    Ok(news)
}

fn json(state: &State) -> Result<String, himeko_store::Error> {
    Ok(serde_json::to_string(state)?)
}

fn succeed(source: &Source, state: &mut State, at: i64, rest: i64) {
    if state.failures > 0 {
        tracing::info!(source = source.name, "a source works again");
    }
    state.succeeded = Some(at);
    state.failures = 0;
    state.error = None;
    let wait = bulletin::wait(
        at,
        source.fastest,
        source.slowest,
        &state.published,
        &state.known,
    );
    state.next = at + wait.max(rest);
}

/// Each failure doubles the pause, up to an hour.
fn fail(source: &Source, state: &mut State, at: i64, trouble: Trouble) {
    state.failures = state.failures.saturating_add(1);
    let backoff = source
        .fastest
        .saturating_mul(1 << state.failures.min(6))
        .min(3600);
    let rest = trouble
        .rest
        .map_or(backoff, |rest| rest.max(source.fastest));
    if state.failures == 1 || state.failures.is_multiple_of(10) {
        tracing::warn!(
            source = source.name,
            error = trouble.text,
            failures = state.failures,
            "a source of news fails"
        );
    }
    state.error = Some(trouble.text);
    state.next = at + rest;
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    #[test]
    fn digests_go_out_at_nine() {
        // 2026-12-26 01:59:59 and 02:00 UTC are 08:59:59 and 09:00 in Vietnam.
        let nine = 1_798_250_400;
        assert_eq!(next_digest(nine - 1), nine);
        assert_eq!(next_digest(nine), nine + 86_400);
    }

    #[test]
    fn activity_is_forgotten_and_bounded() {
        let desk = Desk::default();
        desk.saw(1, 2, 3, 1000);
        assert_eq!(desk.active(1, 1599).map(|place| place.channel), Some(3));
        assert_eq!(desk.active(1, 1600), None);
        for user in 0..6000 {
            desk.saw(user, 2, 3, 1000);
        }
        assert_eq!(desk.seen.lock().unwrap().len(), 5000);
        desk.saw(9000, 2, 3, 2000);
        assert_eq!(desk.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_failing_source_is_asked_less_and_less() {
        let source = &sources::SOURCES[0];
        let mut state = State::default();
        let mut pauses = Vec::new();
        for _ in 0..7 {
            fail(source, &mut state, 0, "x".to_owned().into());
            pauses.push(state.next);
        }
        assert_eq!(pauses, [240, 480, 960, 1920, 3600, 3600, 3600]);
        fail(
            source,
            &mut state,
            0,
            Trouble {
                text: "HTTP 403".into(),
                rest: Some(6 * 3600),
            },
        );
        assert_eq!(state.next, 6 * 3600);
        succeed(source, &mut state, 100, 0);
        assert_eq!((state.failures, &state.error, state.next), (0, &None, 1000));
    }

    /// Answers each request with the next text and returns what was asked.
    async fn server(answers: Vec<&'static str>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 4096];
                let read = stream.read(&mut buffer).await.unwrap();
                asked.push(String::from_utf8_lossy(&buffer[..read]).to_lowercase());
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
            asked
        });
        (address, asked)
    }

    #[tokio::test]
    async fn unchanged_pages_are_not_sent_again_and_refusals_are_respected() {
        crate::ensure_crypto_provider();
        let (address, asked) = server(vec![
            "HTTP/1.1 200 OK\r\nETag: \"a\"\r\nCache-Control: public, max-age=300\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
            "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 77\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ])
        .await;
        let source = Source {
            url: Box::leak(address.into_boxed_str()),
            ..sources::SOURCES[0]
        };
        let (web, mut state) = (reqwest::Client::new(), State::default());
        let Ok(Answer::Page { body, headers }) = fetch(&web, &source, &state).await else {
            panic!("no page")
        };
        assert_eq!((body.as_str(), max_age(&headers)), ("hi", 300));
        state.etag = header(&headers, ETAG);
        assert!(matches!(
            fetch(&web, &source, &state).await,
            Ok(Answer::Same { .. })
        ));
        assert_eq!(
            fetch(&web, &source, &state)
                .await
                .err()
                .and_then(|trouble| trouble.rest),
            Some(77)
        );
        assert_eq!(
            fetch(&web, &source, &state)
                .await
                .err()
                .and_then(|trouble| trouble.rest),
            Some(6 * 3600)
        );
        let asked = asked.await.unwrap();
        assert!(!asked[0].contains("if-none-match") && asked[1].contains("if-none-match: \"a\""));
    }

    /// Asks every real source once: `cargo test live_sources -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks the real sources"]
    async fn live_sources() {
        crate::ensure_crypto_provider();
        let web = reqwest::Client::builder()
            .user_agent("feed-check/1.0")
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap();
        let looks = sources::SOURCES.iter().map(|source| {
            let web = &web;
            async move {
                let started = std::time::Instant::now();
                let result = match fetch(web, source, &State::default()).await {
                    Ok(Answer::Page { body, .. }) => sources::read(source, &body),
                    Ok(Answer::Same { .. }) => Err("unchanged".into()),
                    Err(trouble) => Err(trouble.text),
                };
                (source, started.elapsed().as_millis(), result)
            }
        });
        let mut broken = 0;
        for (source, took, result) in futures::future::join_all(looks).await {
            match result {
                Ok(page) => {
                    let first = page.items.first();
                    println!(
                        "ok   {:<22} {took:>5} ms {:>3} {:?}",
                        source.name,
                        page.items.len(),
                        first.map(|item| (item.category, &item.title, item.published, &item.url))
                    );
                }
                Err(error) => {
                    broken += 1;
                    println!("FAIL {:<22} {took:>5} ms {error}", source.name);
                }
            }
        }
        assert_eq!(broken, 0);
    }
}
