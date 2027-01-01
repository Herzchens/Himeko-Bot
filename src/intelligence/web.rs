//! Looks things up on the web, through services that search for programs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{Snapshot, now};
use crate::config::{Config, SearchKind, SearchProvider};

const TIMEOUT: Duration = Duration::from_secs(15);
const LONGEST_ANSWER: usize = 1024 * 1024;
const LONGEST_QUERY: usize = 300;
const LONGEST_TEXT: usize = 900;
const RESULTS: usize = 5;
/// More are asked for, so that there is something to choose from.
const CANDIDATES: usize = 10;
/// Who checks what they write. Anything below these domains counts as well.
const RELIABLE: &[&str] = &[
    "gov.vn",
    "chinhphu.vn",
    "quochoi.vn",
    "dangcongsan.vn",
    "gov",
    "int",
    "wikipedia.org",
    "britannica.com",
    "nhandan.vn",
    "qdnd.vn",
    "cand.com.vn",
    "vtv.vn",
    "vov.vn",
    "baochinhphu.vn",
    "vietnamplus.vn",
    "vnexpress.net",
    "tuoitre.vn",
    "thanhnien.vn",
    "dantri.com.vn",
    "vietnamnet.vn",
    "laodong.vn",
    "tienphong.vn",
    "sggp.org.vn",
    "baovephapluat.vn",
    "kinhtedothi.vn",
    "sjc.com.vn",
    "pnj.com.vn",
    "cafef.vn",
    "reuters.com",
    "apnews.com",
    "bbc.com",
    "bbc.co.uk",
    "theguardian.com",
    "nytimes.com",
    "cnn.com",
    "nature.com",
    "who.int",
    "github.com",
    "python.org",
    "microsoft.com",
    "apple.com",
    "hoyoverse.com",
    "steampowered.com",
    "fifa.com",
    "uefa.com",
    "nasa.gov",
];

pub struct Search {
    web: reqwest::Client,
    config: Arc<Snapshot<Config>>,
    /// Searches of a day (days since 1970) with each service.
    spent: Mutex<(i64, HashMap<SearchKind, u32>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Page {
    title: String,
    url: String,
    date: String,
    text: String,
}

/// What both services answer with, as far as it matters here.
#[derive(Deserialize)]
struct Answer {
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    title: Option<String>,
    url: String,
    /// Tavily
    content: Option<String>,
    published_date: Option<String>,
    /// Exa
    #[serde(default)]
    highlights: Vec<String>,
    #[serde(rename = "publishedDate")]
    published: Option<String>,
}

impl Search {
    pub fn new(config: Arc<Snapshot<Config>>) -> Self {
        Self {
            web: crate::app::web_client(reqwest::redirect::Policy::none()),
            config,
            spent: Mutex::default(),
        }
    }

    pub fn is_on(&self) -> bool {
        !self.config.get().intelligence.search.is_empty()
    }

    /// What the web says, for the model. The next service is asked if one
    /// fails or has done its share of the day.
    pub async fn look_up(&self, query: &str) -> Result<String, String> {
        let query = without_ids(query);
        if query.is_empty() {
            return Err("the query is empty".into());
        }
        let config = self.config.get();
        for service in &config.intelligence.search {
            if !self.spend(service, now() / 86_400) {
                continue;
            }
            match self.ask(service, &query).await {
                Ok(pages) => {
                    tracing::debug!(service = ?service.kind, pages = pages.len(), "searched the web");
                    return Ok(listed(&best(pages)));
                }
                Err(error) => {
                    tracing::warn!(service = ?service.kind, %error, "cannot search the web");
                }
            }
        }
        Err("the web cannot be searched right now".into())
    }

    /// Counts a search, unless the day's share is used up.
    fn spend(&self, service: &SearchProvider, today: i64) -> bool {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        if spent.0 != today {
            *spent = (today, HashMap::new());
        }
        let used = spent.1.entry(service.kind).or_default();
        let free = service.daily_requests == 0 || *used < service.daily_requests;
        if free {
            *used += 1;
        }
        free
    }

    async fn ask(&self, service: &SearchProvider, query: &str) -> Result<Vec<Page>, String> {
        let network = |error: reqwest::Error| error.without_url().to_string();
        let (url, body) = request(service.kind, query);
        let asked = self.web.post(url).timeout(TIMEOUT);
        let mut answer = asked
            .bearer_auth(service.api_key.expose())
            .json(&body)
            .send()
            .await
            .map_err(network)?;
        if !answer.status().is_success() {
            return Err(format!("the service answered {}", answer.status().as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(network)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > LONGEST_ANSWER {
                return Err("the answer is too long".into());
            }
        }
        read(&bytes)
    }
}

/// Whether a page from last week is too old to answer a question.
pub fn is_of_today(query: &str) -> bool {
    let query = query.to_lowercase();
    [
        "hôm nay",
        "giá vàng",
        "giá xăng",
        "tỷ giá",
        "tỉ giá",
        "thời tiết",
        "tỉ số",
        "tỷ số",
        "weather",
        "score",
        "today",
    ]
    .iter()
    .any(|sign| query.contains(sign))
}

fn request(kind: SearchKind, query: &str) -> (&'static str, Value) {
    match kind {
        SearchKind::Tavily => (
            "https://api.tavily.com/search",
            if is_of_today(query) {
                json!({"query": query, "max_results": CANDIDATES, "search_depth": "basic", "time_range": "week"})
            } else {
                json!({"query": query, "max_results": CANDIDATES, "search_depth": "basic"})
            },
        ),
        SearchKind::Exa => (
            "https://api.exa.ai/search",
            json!({
                "query": query,
                "numResults": CANDIDATES,
                "contents": {"highlights": true},
                "moderation": true,
            }),
        ),
    }
}

fn read(bytes: &[u8]) -> Result<Vec<Page>, String> {
    let answer: Answer =
        serde_json::from_slice(bytes).map_err(|_| "the answer cannot be understood")?;
    let one_line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(answer
        .results
        .into_iter()
        .filter(|found| found.url.starts_with("https://") || found.url.starts_with("http://"))
        .take(CANDIDATES)
        .map(|found| Page {
            title: crate::call::shorten(&one_line(found.title.unwrap_or_default()), 150),
            url: found.url,
            date: found.published_date.or(found.published).unwrap_or_default(),
            text: crate::call::shorten(
                &one_line(
                    found
                        .content
                        .unwrap_or_else(|| found.highlights.join(" … ")),
                ),
                LONGEST_TEXT,
            ),
        })
        .collect())
}

/// Whoever copies from others is left out once two others are there.
fn best(mut pages: Vec<Page>) -> Vec<Page> {
    pages.sort_by_key(|page| !is_reliable(&page.url));
    let good = pages.iter().filter(|page| is_reliable(&page.url)).count();
    pages.truncate(if good >= 2 {
        good.min(RESULTS)
    } else {
        RESULTS
    });
    pages
}

fn is_reliable(url: &str) -> bool {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    RELIABLE.iter().any(|known| {
        host.strip_suffix(known)
            .is_some_and(|before| before.is_empty() || before.ends_with('.'))
    })
}

fn listed(pages: &[Page]) -> String {
    if pages.is_empty() {
        return "nothing found".into();
    }
    pages
        .iter()
        .map(|page| {
            let date = match page.date.as_str() {
                "" => String::new(),
                date => format!(" ({date})"),
            };
            format!("{}{date}\n<{}>\n{}", page.title, page.url, page.text)
        })
        .collect::<Vec<_>>()
        .join("\n---\n")
}

/// Discord IDs say who somebody is and find nothing.
fn without_ids(query: &str) -> String {
    let words = query.split_whitespace().filter(|word| {
        let digits = word.chars().filter(char::is_ascii_digit).count();
        !(17..=20).contains(&digits)
    });
    let query: Vec<&str> = words.collect();
    query.join(" ").chars().take(LONGEST_QUERY).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_pages_give_way_to_reliable_ones() {
        let page = |url: &str| Page {
            title: String::new(),
            url: url.into(),
            date: String::new(),
            text: String::new(),
        };
        let urls = |pages: Vec<Page>| -> Vec<String> {
            best(pages).into_iter().map(|page| page.url).collect()
        };
        let (junk, fake) = ("https://copied.example/a", "https://notvtv.vn/a");
        let (one, two) = ("https://vtv.vn/a", "https://vi.wikipedia.org/wiki/A");
        assert_eq!(
            urls(vec![page(junk), page(one), page(fake), page(two)]),
            [one, two]
        );
        // One alone may have nothing to say about it.
        assert_eq!(urls(vec![page(junk), page(one)]), [one, junk]);
    }

    fn search(services: &str) -> Search {
        let config = Config::parse(&format!(
            "bot: {{token: a.b.c, owner_id: 1}}\nintelligence: {{search: [{services}]}}\n"
        ));
        Search::new(Arc::new(Snapshot::new(config.unwrap())))
    }

    #[test]
    fn answers_of_both_services_are_read() {
        let tavily = br#"{"query":"q","results":[{"title":"A\n b","url":"https://a.example","content":"one  two","score":0.9,"published_date":"2026-12-01"},{"title":"x","url":"javascript:alert(1)","content":"bad"}]}"#;
        assert_eq!(
            listed(&read(tavily).unwrap()),
            "A b (2026-12-01)\n<https://a.example>\none two"
        );
        let exa = br#"{"requestId":"r","results":[{"title":null,"url":"https://b.example","publishedDate":null,"highlights":["one","two"]}]}"#;
        assert_eq!(
            listed(&read(exa).unwrap()),
            "\n<https://b.example>\none … two"
        );
        assert_eq!(
            listed(&read(br#"{"results":[]}"#).unwrap()),
            "nothing found"
        );
        assert!(read(b"<html>").is_err());
    }

    #[test]
    fn a_query_says_nobody_s_id() {
        assert_eq!(
            without_ids("ai là <@929418213593342032> 929418213593342032 năm 2026"),
            "ai là năm 2026"
        );
        assert_eq!(without_ids(&"a".repeat(999)).len(), LONGEST_QUERY);
    }

    #[test]
    fn each_service_has_its_share_of_a_day() {
        let search = search(
            "{kind: tavily, api_key: k, daily_requests: 2}, {kind: exa, api_key: e, daily_requests: 0}",
        );
        let config = search.config.get();
        let [tavily, exa] = &config.intelligence.search[..] else {
            panic!("two services");
        };
        assert!(search.spend(tavily, 1) && search.spend(tavily, 1));
        assert!(!search.spend(tavily, 1), "used up");
        assert!((0..99).all(|_| search.spend(exa, 1)), "without a limit");
        assert!(search.spend(tavily, 2), "a new day");
    }

    #[tokio::test]
    async fn without_a_service_nothing_is_asked() {
        let search = search("");
        assert!(!search.is_on());
        assert!(search.look_up("q").await.is_err());
    }

    /// `HIMEKO_AI_CONFIG=config.yml cargo test live_search -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks the real services with the owner's credentials"]
    async fn live_search() {
        crate::ensure_crypto_provider();
        let path = std::env::var("HIMEKO_AI_CONFIG").expect("a configuration with search");
        let config = Config::load(path.as_ref()).unwrap();
        let search = Search::new(Arc::new(Snapshot::new(config.clone())));
        for service in &config.intelligence.search {
            let pages = search
                .ask(service, "phiên bản Genshin Impact mới nhất")
                .await;
            let pages = pages.unwrap_or_else(|error| panic!("{:?}: {error}", service.kind));
            assert!(!pages.is_empty() && pages.iter().all(|page| !page.text.is_empty()));
            println!("{:?}:\n{}\n", service.kind, listed(&pages));
        }
    }
}
