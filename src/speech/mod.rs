//! Reading messages aloud in voice channels.

pub mod audio;
pub mod provider;
pub mod rooms;
pub mod session;

/// A text typed for Himeko, without a message around it.
pub fn plain(text: &str) -> String {
    use himeko_core::text::filter::{Source, speakable};
    speakable(&Source {
        content: text,
        ..Source::default()
    })
}

/// Real measurements, for the record. They need the network and take a while.
#[cfg(test)]
pub use measurements::silent_room;

#[cfg(test)]
mod measurements {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use himeko_core::settings::{Attribution, ServerSettings};
    use himeko_store::Store;

    use super::audio::Pcm;
    use super::provider::{Error, Piece};
    use super::rooms::Room;
    use super::session::{Future_, Health, Output, Playing, Said, Session, Voice};
    use crate::app::{App, Snapshot};
    use crate::config::Config;

    /// Takes as long as the sound, a tenth of it to save time.
    struct Silent;
    struct Sound(tokio::time::Instant);

    impl Playing for Sound {
        fn ended(&mut self) -> Future_<'_, Result<(), String>> {
            Box::pin(async {
                tokio::time::sleep_until(self.0).await;
                Ok(())
            })
        }
        fn pause(&self, _: bool) {}
    }

    impl Output for Silent {
        fn play(&self, pcm: Pcm) -> Future_<'_, Result<Box<dyn Playing>, String>> {
            let end = tokio::time::Instant::now() + Duration::from_secs_f64(pcm.seconds() / 10.0);
            Box::pin(async move { Ok(Box::new(Sound(end)) as Box<dyn Playing>) })
        }
    }

    struct Mute;

    impl Voice for Mute {
        fn speak<'a>(&'a self, _: &'a Piece) -> Future_<'a, Result<Pcm, Error>> {
            Box::pin(std::future::pending())
        }
    }

    pub fn silent_room(channel: u64) -> Room {
        Room {
            session: Session::start(
                Arc::new(Mute),
                Arc::new(Silent),
                Arc::new(Health::default()),
            ),
            owner: 1,
            channel,
            text: 2,
            deserted: None,
            lost: false,
        }
    }

    fn memory() -> String {
        if cfg!(windows) {
            let filter = format!("PID eq {}", std::process::id());
            let out = std::process::Command::new("tasklist")
                .args(["/FI", &filter, "/FO", "CSV", "/NH"])
                .output()
                .unwrap();
            let line = String::from_utf8_lossy(&out.stdout).into_owned();
            return line
                .trim()
                .rsplit("\",\"")
                .next()
                .unwrap_or_default()
                .to_owned();
        }
        std::fs::read_to_string("/proc/self/status")
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with("VmRSS") || line.starts_with("Threads"))
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "asks the real service"]
    async fn live_speech() {
        const TEXTS: [&str; 4] = [
            "Xin chào mọi người.",
            "Tối nay chín giờ mình chơi game nhé, ai rảnh thì vào phòng thoại.",
            "Bạn nhớ update Discord rồi restart lại máy nhé.",
            "Hello everyone, tối nay mình học tiếng Nhật, こんにちは.",
        ];
        println!("start: {}", memory());
        let config = Config::parse("bot: {token: a.b.c, owner_id: 1}\n").unwrap();
        let app = App::new(
            Arc::new(Snapshot::new(config)),
            "config.yml".into(),
            Store::in_memory().await.unwrap(),
        )
        .await
        .unwrap();
        println!("app loaded: {}", memory());

        let settings = ServerSettings::default();
        let started = Instant::now();
        app.speech
            .prepare(&app, &settings, 1, TEXTS[3].to_owned())
            .await
            .unwrap()
            .unwrap();
        println!(
            "first text: {} ms, {}",
            started.elapsed().as_millis(),
            memory()
        );

        for (kind, rooms, rounds, gap) in [("alone", 1, 5, 1200), ("three rooms", 3, 3, 0)] {
            let health = Arc::<Health>::default();
            let voice = Arc::clone(&app.speech.synthesizer) as Arc<dyn Voice>;
            let sessions: Vec<_> = (0..rooms)
                .map(|_| Session::start(Arc::clone(&voice), Arc::new(Silent), Arc::clone(&health)))
                .collect();
            let mut order = 0;
            for _ in 0..rounds {
                for session in &sessions {
                    order += 1;
                    session.attribute(Attribution::Disabled, 30);
                    let (text, written) = (TEXTS[order as usize % TEXTS.len()], Instant::now());
                    let pieces = app
                        .speech
                        .prepare(&app, &settings, 1, text.to_owned())
                        .await
                        .unwrap()
                        .unwrap();
                    let said = Said {
                        order,
                        user: 1,
                        author: 1,
                        preview: String::new(),
                        pieces,
                        name: None,
                        written,
                    };
                    assert!(session.say(said).is_ok());
                }
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            let done = || health.played.load(std::sync::atomic::Ordering::Relaxed);
            for _ in 0..200 {
                if done() == order {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            println!(
                "{kind}: {}/{order} read, {:?} ms (P50, P95), {}",
                done(),
                health.percentiles().unwrap(),
                memory()
            );
            assert_eq!(done(), order);
        }
    }
}
