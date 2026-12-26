//! The services that turn text into speech.
//!
//! Both are unofficial interfaces of public services, and whether this use is
//! permitted has not been confirmed. When one refuses, Himeko does not try to
//! get around it: Edge gives way to gTTS, and gTTS reports an error.

use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use himeko_core::settings::{Gender, Speed};
use himeko_core::text::chunk;
use himeko_core::text::language::{Language, Segment};
use msedge_tts::tts::SpeechConfig;
use tokio::sync::Semaphore;

use super::audio::{self, Pcm};
use crate::app::Snapshot;
use crate::config::{Config, Provider};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub language: Language,
    pub gender: Gender,
    pub speed: Speed,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the speech service answered {0}")]
    Status(u16),
    #[error("the speech service sent something that is not audio")]
    NotAudio,
    #[error("the speech service cannot be reached: {0}")]
    Network(String),
    #[error("the speech service took too long")]
    Timeout,
    #[error(transparent)]
    Audio(#[from] audio::Error),
    #[error("speech synthesis was stopped")]
    Stopped,
}

impl Error {
    /// Whether the same request may work a moment later.
    const fn is_passing(&self) -> bool {
        match self {
            Self::Status(status) => matches!(*status, 408 | 500..),
            Self::Network(_) | Self::Timeout => true,
            _ => false,
        }
    }
}

/// gTTS takes 100 characters. Edge takes far more, but shorter requests are
/// heard sooner.
const GTTS_LIMIT: usize = 100;
const EDGE_LIMIT: usize = 300;
/// Requests at the same time, for all servers together.
const PARALLEL: usize = 8;
const ATTEMPTS: u32 = 3;
const GTTS_TIMEOUT: Duration = Duration::from_secs(10);
const EDGE_TIMEOUT: Duration = Duration::from_secs(15);
/// How long Edge is left alone after it failed, in seconds.
const EDGE_REST: i64 = 300;
/// And after it refused, which a few minutes do not change.
const EDGE_REFUSED_REST: i64 = 3600;

pub struct Synthesizer {
    web: reqwest::Client,
    config: Arc<Snapshot<Config>>,
    gate: Semaphore,
    edge_resting_until: AtomicI64,
    last_error: Mutex<Option<(i64, String)>>,
    endpoint: String,
}

impl Synthesizer {
    pub fn new(web: reqwest::Client, config: Arc<Snapshot<Config>>) -> Self {
        Self {
            web,
            config,
            gate: Semaphore::new(PARALLEL),
            edge_resting_until: AtomicI64::new(0),
            last_error: Mutex::default(),
            endpoint: "https://translate.google.com/translate_tts".into(),
        }
    }

    /// The provider in use right now.
    pub fn provider(&self) -> Provider {
        let wanted = self.config.get().speech.provider;
        if wanted == Provider::Edge && crate::app::now() < self.edge_resting_until.load(Relaxed) {
            Provider::Gtts
        } else {
            wanted
        }
    }

    pub fn last_error(&self) -> Option<(i64, String)> {
        self.last_error.lock().ok()?.clone()
    }

    /// Cuts segments into requests for the provider in use.
    pub fn pieces(&self, segments: Vec<Segment>, gender: Gender, speed: Speed) -> Vec<Piece> {
        let provider = self.provider();
        let mut pieces = Vec::new();
        for segment in segments {
            let parts = match provider {
                Provider::Gtts => chunk::split(&segment.text, GTTS_LIMIT, |_| 1),
                Provider::Edge => chunk::split(&segment.text, EDGE_LIMIT, |_| 1),
            };
            pieces.extend(parts.into_iter().map(|text| Piece {
                text: text.to_owned(),
                language: segment.language,
                gender,
                speed,
            }));
        }
        pieces
    }

    pub async fn speak(&self, piece: &Piece) -> Result<Pcm, Error> {
        let result = self.synthesize(piece).await;
        if let Err(error) = &result
            && let Ok(mut last) = self.last_error.lock()
        {
            *last = Some((crate::app::now(), error.to_string()));
        }
        let (mp3, speed) = (result?, piece.speed);
        // Decoding takes milliseconds of pure work.
        tokio::task::spawn_blocking(move || audio::decode(mp3)?.at(speed))
            .await
            .map_err(|_| Error::Stopped)?
            .map_err(Error::from)
    }

    async fn synthesize(&self, piece: &Piece) -> Result<Vec<u8>, Error> {
        if self.provider() == Provider::Edge {
            match self.retry(EDGE_TIMEOUT, || self.edge(piece)).await {
                Ok(mp3) => return Ok(mp3),
                Err(error) => {
                    tracing::warn!(%error, "Edge TTS failed, using gTTS for a while; voices cannot be chosen there");
                    let refused = matches!(error, Error::Status(400..500));
                    let rest = if refused {
                        EDGE_REFUSED_REST
                    } else {
                        EDGE_REST
                    };
                    self.edge_resting_until
                        .store(crate::app::now() + rest, Relaxed);
                }
            }
        }
        // A piece that was cut for Edge may be too long for gTTS.
        let mut mp3 = Vec::new();
        for text in chunk::split(&piece.text, GTTS_LIMIT, |_| 1) {
            mp3.extend(
                self.retry(GTTS_TIMEOUT, || self.gtts(text, piece.language))
                    .await?,
            );
        }
        Ok(mp3)
    }

    async fn retry<F: Future<Output = Result<Vec<u8>, Error>>>(
        &self,
        limit: Duration,
        request: impl Fn() -> F,
    ) -> Result<Vec<u8>, Error> {
        let mut attempt = 1;
        loop {
            let result = {
                let _turn = self.gate.acquire().await.map_err(|_| Error::Stopped)?;
                tokio::time::timeout(limit, request())
                    .await
                    .unwrap_or(Err(Error::Timeout))
            };
            match result {
                Err(error) if error.is_passing() && attempt < ATTEMPTS => {
                    tracing::debug!(attempt, %error, "speech request failed");
                    tokio::time::sleep(Duration::from_millis(200 * u64::from(attempt))).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    async fn gtts(&self, text: &str, language: Language) -> Result<Vec<u8>, Error> {
        let length = text.chars().count().to_string();
        let code = if language == Language::Chinese {
            "zh-CN"
        } else {
            language.code()
        };
        let query = [
            ("ie", "UTF-8"),
            ("client", "tw-ob"),
            ("tl", code),
            ("q", text),
            ("textlen", length.as_str()),
            ("idx", "0"),
            ("total", "1"),
        ];
        // The address holds what somebody wrote, so errors go without it.
        let network = |error: reqwest::Error| Error::Network(error.without_url().to_string());
        let answer = self
            .web
            .get(&self.endpoint)
            .query(&query)
            .send()
            .await
            .map_err(network)?;
        if !answer.status().is_success() {
            return Err(Error::Status(answer.status().as_u16()));
        }
        let kind = answer
            .headers()
            .get("content-type")
            .and_then(|kind| kind.to_str().ok())
            .unwrap_or_default();
        if !kind.starts_with("audio/") {
            return Err(Error::NotAudio);
        }
        let mp3 = answer.bytes().await.map_err(network)?.to_vec();
        if mp3.is_empty() {
            Err(Error::NotAudio)
        } else {
            Ok(mp3)
        }
    }

    async fn edge(&self, piece: &Piece) -> Result<Vec<u8>, Error> {
        let config = self.config.get();
        let speech = SpeechConfig {
            voice_name: config.speech.voice(piece.language, piece.gender),
            audio_format: "audio-24khz-48kbitrate-mono-mp3".into(),
            pitch: config.speech.pitch,
            rate: config.speech.rate,
            volume: 0,
        };
        let mut client = msedge_tts::tts::client::tokio_runtime::connect_async()
            .await
            .map_err(edge_error)?;
        let mp3 = client
            .synthesize(&escape(&piece.text), &speech)
            .await
            .map_err(edge_error)?
            .audio_bytes;
        if mp3.is_empty() {
            Err(Error::NotAudio)
        } else {
            Ok(mp3)
        }
    }
}

/// A refusal is told apart from a connection that broke.
fn edge_error(error: msedge_tts::error::Error) -> Error {
    match error {
        msedge_tts::error::Error::TungsteniteError(tungstenite::Error::Http(answer)) => {
            Error::Status(answer.status().as_u16())
        }
        error => Error::Network(error.to_string()),
    }
}

/// The text goes into an XML document.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    fn synthesizer(provider: &str) -> Synthesizer {
        crate::ensure_crypto_provider();
        let config =
            format!("bot: {{token: a.b.c, owner_id: 1}}\nspeech: {{provider: {provider}}}\n");
        Synthesizer::new(
            reqwest::Client::new(),
            Arc::new(Snapshot::new(Config::parse(&config).unwrap())),
        )
    }

    /// Answers one connection after the other and counts them.
    async fn serve(answers: Vec<&'static str>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/tts", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for answer in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 8192];
                let read = socket.read(&mut buffer).await.unwrap();
                requests.push(
                    String::from_utf8_lossy(&buffer[..read])
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                );
                socket.write_all(answer.as_bytes()).await.unwrap();
            }
            requests
        });
        (address, task)
    }

    fn piece(text: &str) -> Piece {
        Piece {
            text: text.into(),
            language: Language::Vietnamese,
            gender: Gender::Female,
            speed: Speed::default(),
        }
    }

    const BUSY: &str = "HTTP/1.1 503 Busy\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    const LIMITED: &str =
        "HTTP/1.1 429 Slow down\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    const AUDIO: &str = "HTTP/1.1 200 OK\r\ncontent-type: audio/mpeg\r\ncontent-length: 3\r\nconnection: close\r\n\r\nmp3";

    #[tokio::test]
    async fn a_passing_failure_is_retried_and_a_refusal_is_respected() {
        let mut synthesizer = synthesizer("gtts");
        let (address, served) = serve(vec![BUSY, AUDIO]).await;
        synthesizer.endpoint = address;
        assert_eq!(
            synthesizer.synthesize(&piece("xin chào")).await.unwrap(),
            b"mp3"
        );
        let requests = served.await.unwrap();
        assert!(
            requests.len() == 2
                && requests[0].contains("tl=vi")
                && requests[0].contains("textlen=8")
        );

        let (address, served) = serve(vec![LIMITED]).await;
        synthesizer.endpoint = address;
        assert!(matches!(
            synthesizer.speak(&piece("xin chào")).await,
            Err(Error::Status(429))
        ));
        assert_eq!(served.await.unwrap().len(), 1);
        assert!(synthesizer.last_error().unwrap().1.contains("429"));
    }

    #[tokio::test]
    async fn errors_do_not_repeat_what_was_written() {
        let mut synthesizer = synthesizer("gtts");
        // Nothing listens on this port.
        synthesizer.endpoint = "http://127.0.0.1:9/tts".into();
        let error = synthesizer
            .gtts("bí mật", Language::Vietnamese)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Network(_)) && !error.to_string().contains("b%C3"),
            "{error}"
        );
    }

    #[test]
    fn pieces_fit_the_provider_and_keep_every_word() {
        let text = "một hai ba bốn năm sáu bảy tám chín mười. ".repeat(12);
        let segment = || {
            vec![Segment {
                language: Language::Vietnamese,
                text: text.trim().to_owned(),
            }]
        };
        for (provider, limit) in [("gtts", GTTS_LIMIT), ("edge", EDGE_LIMIT)] {
            let pieces = synthesizer(provider).pieces(segment(), Gender::Male, Speed::default());
            assert!(
                pieces.iter().all(
                    |piece| piece.text.chars().count() <= limit && piece.gender == Gender::Male
                )
            );
            let joined = pieces
                .iter()
                .map(|piece| piece.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(joined, text.trim());
        }
    }

    #[test]
    fn edge_rests_after_a_failure() {
        let synthesizer = synthesizer("edge");
        assert_eq!(synthesizer.provider(), Provider::Edge);
        synthesizer
            .edge_resting_until
            .store(crate::app::now() + 10, Relaxed);
        assert_eq!(synthesizer.provider(), Provider::Gtts);
    }

    #[test]
    fn text_cannot_break_out_of_the_document() {
        assert_eq!(escape("a<b>&\"'\u{1}"), "a&lt;b&gt;&amp;&quot;&apos; ");
    }

    #[test]
    fn a_refusal_by_edge_is_not_a_passing_failure() {
        let answer = |status: u16| {
            let answer = tungstenite::http::Response::builder()
                .status(status)
                .body(None)
                .unwrap();
            edge_error(tungstenite::Error::Http(Box::new(answer)).into())
        };
        assert!(matches!(answer(403), Error::Status(403)) && !answer(403).is_passing());
        assert!(answer(503).is_passing());
        assert!(edge_error(tungstenite::Error::ConnectionClosed.into()).is_passing());
    }

    /// Asks a real service for a sentence in every language.
    async fn ask(provider: &str) {
        let mut synthesizer = synthesizer(provider);
        synthesizer.web = reqwest::Client::builder()
            .user_agent("HimekoBot/2.0")
            .build()
            .unwrap();
        let mut failures = Vec::new();
        for (language, text) in [
            (Language::Vietnamese, "Xin chào, mình là Himeko."),
            (Language::English, "Hello, I am Himeko."),
            (Language::Japanese, "こんにちは、ヒメコです。"),
            (Language::Chinese, "你好，我是姬子。"),
            (Language::Korean, "안녕하세요, 히메코입니다."),
        ] {
            for gender in [Gender::Female, Gender::Male] {
                let piece = Piece {
                    language,
                    gender,
                    ..piece(text)
                };
                let started = std::time::Instant::now();
                let sound = if provider == "edge" {
                    synthesizer.edge(&piece).await
                } else {
                    synthesizer.gtts(text, language).await
                };
                match sound.and_then(|mp3| Ok(audio::decode(mp3)?)) {
                    Ok(pcm) => println!(
                        "{provider} {} {gender:?}: {:.2} s at {} Hz after {} ms",
                        language.code(),
                        pcm.seconds(),
                        pcm.rate,
                        started.elapsed().as_millis()
                    ),
                    Err(error) => failures.push(format!("{language:?} {gender:?}: {error}")),
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[tokio::test]
    #[ignore = "asks the real service"]
    async fn live_gtts() {
        ask("gtts").await;
    }

    #[tokio::test]
    #[ignore = "asks the real service"]
    async fn live_edge() {
        ask("edge").await;
    }
}
