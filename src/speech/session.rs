//! One voice channel: what is waiting, what is being said, and stopping it.
//!
//! Messages are said in the order they were written. The next few are already
//! being synthesized while one is playing. Everything that belongs to a message
//! lives in its [`Item`], so dropping it cancels its requests and its sound.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use himeko_core::settings::Attribution;
use himeko_core::speaker::{self, Heard};
use tokio::sync::{Notify, mpsc};
use tokio::task::AbortHandle;

use super::audio::Pcm;
use super::provider::{Error, Piece};

pub type Future_<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Synthesis, replaceable in tests.
pub trait Voice: Send + Sync + 'static {
    fn speak<'a>(&'a self, piece: &'a Piece) -> Future_<'a, Result<Pcm, Error>>;
}

/// The voice channel, replaceable in tests.
pub trait Output: Send + Sync + 'static {
    fn play(&self, pcm: Pcm) -> Future_<'_, Result<Box<dyn Playing>, String>>;
}

/// A sound that is being heard. Dropping it stops it.
pub trait Playing: Send {
    /// Fails if the sound could not be played.
    fn ended(&mut self) -> Future_<'_, Result<(), String>>;
    fn pause(&self, paused: bool);
}

/// Messages waiting in one channel.
pub const LONGEST_QUEUE: usize = 50;
/// Messages that are synthesized ahead.
const AHEAD: usize = 3;
/// How much longer than its length a sound may take before it counts as stuck.
const PATIENCE: Duration = Duration::from_secs(15);
/// Requests at the same time for one message.
const PARALLEL: usize = 3;

/// Where a text written now belongs among messages, whose IDs hold their time.
pub const fn order_at(milliseconds: u64) -> u64 {
    /// The first millisecond of 2015, where Discord starts to count.
    const EPOCH: u64 = 1_420_070_400_000;
    milliseconds.saturating_sub(EPOCH) << 22
}

#[derive(Clone)]
pub struct Said {
    /// Discord's ID of the message, which grows with time. Events are handled
    /// side by side, so messages may arrive here in another order.
    pub order: u64,
    /// Who had it read. That may be the words of somebody else.
    pub user: u64,
    /// Whose words they are.
    pub author: u64,
    /// Shown in the queue.
    pub preview: String,
    pub pieces: Vec<Piece>,
    /// The speaker's name, if it may have to be said.
    pub name: Option<Piece>,
    pub written: Instant,
}

struct Item {
    id: u64,
    said: Said,
    sound: Option<Sound>,
}

/// Audio on its way. Dropping it stops the requests.
struct Sound {
    name: mpsc::Receiver<Result<Pcm, Error>>,
    pieces: mpsc::Receiver<Result<Pcm, Error>>,
    task: AbortHandle,
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Item>,
    current: Option<(u64, u64, String)>,
    /// Items up to this one are not to be heard any more.
    stopped: u64,
    skipped: Option<u64>,
    next: u64,
    paused: bool,
    closed: bool,
    last: Option<Heard>,
    attribution: Attribution,
    silence: u32,
}

#[derive(Default)]
pub struct Health {
    /// From the message to its first sound or answer, in milliseconds.
    pub waits: Mutex<VecDeque<u64>>,
    pub played: std::sync::atomic::AtomicU64,
    pub failed: std::sync::atomic::AtomicU64,
}

impl Health {
    pub(crate) fn heard(&self, wait: u64) {
        self.played
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        if waits.len() >= 512 {
            waits.pop_front();
        }
        waits.push_back(wait);
    }

    /// The middle and the 95th percentile.
    pub fn percentiles(&self) -> Option<(u64, u64)> {
        let mut waits: Vec<u64> = self
            .waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .copied()
            .collect();
        waits.sort_unstable();
        let at = |percent: usize| {
            waits
                .get((waits.len().checked_sub(1)?) * percent / 100)
                .copied()
        };
        Some((at(50)?, at(95)?))
    }
}

pub struct Session {
    state: Mutex<State>,
    changed: Notify,
    voice: Arc<dyn Voice>,
    health: Arc<Health>,
    started: Instant,
}

/// Who wrote a message, and how it begins.
pub type Line = (u64, String);

#[derive(Debug, PartialEq, Eq)]
pub struct Full;

/// Takes out the newest message of whoever fills the queue, if that is not the
/// one who wants to say something. Nobody can keep the others from being heard.
fn make_room(state: &mut State, user: u64) -> bool {
    let mut waiting = HashMap::<u64, usize>::new();
    for item in &state.waiting {
        *waiting.entry(item.said.user).or_default() += 1;
    }
    let own = waiting.get(&user).copied().unwrap_or_default();
    let Some((most, count)) = waiting.into_iter().max_by_key(|(_, count)| *count) else {
        return false;
    };
    if count <= own + 1 {
        return false;
    }
    let last = state
        .waiting
        .iter()
        .rposition(|item| item.said.user == most);
    last.and_then(|at| state.waiting.remove(at)).is_some()
}

impl Session {
    /// Starts the worker, which ends when the session is closed.
    pub fn start(voice: Arc<dyn Voice>, output: Arc<dyn Output>, health: Arc<Health>) -> Arc<Self> {
        let session = Arc::new(Self {
            state: Mutex::default(),
            changed: Notify::new(),
            voice,
            health,
            started: Instant::now(),
        });
        tokio::spawn(Arc::clone(&session).work(output));
        session
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn attribute(&self, attribution: Attribution, silence: u32) {
        let mut state = self.state();
        state.attribution = attribution;
        state.silence = silence;
    }

    pub fn say(&self, said: Said) -> Result<(), Full> {
        let mut state = self.state();
        if state.closed || state.waiting.len() >= LONGEST_QUEUE && !make_room(&mut state, said.user)
        {
            return Err(Full);
        }
        state.next += 1;
        let id = state.next;
        let at = state
            .waiting
            .iter()
            .rposition(|item| item.said.order <= said.order)
            .map_or(0, |before| before + 1);
        state.waiting.insert(
            at,
            Item {
                id,
                said,
                sound: None,
            },
        );
        self.prepare(&mut state);
        drop(state);
        self.changed.notify_one();
        Ok(())
    }

    /// Starts synthesis for the first few that wait.
    fn prepare(&self, state: &mut State) {
        for item in state.waiting.iter_mut().take(AHEAD) {
            if item.sound.is_none() {
                item.sound = Some(self.synthesize(&item.said));
            }
        }
    }

    fn synthesize(&self, said: &Said) -> Sound {
        let (name_out, name) = mpsc::channel(1);
        let (out, pieces) = mpsc::channel(PARALLEL);
        let voice = Arc::clone(&self.voice);
        let (first, rest) = (said.name.clone(), said.pieces.clone());
        let task = tokio::spawn(async move {
            let speaker = async {
                if let Some(piece) = first {
                    let _ = name_out.send(voice.speak(&piece).await).await;
                }
            };
            let text = async {
                let speak = |piece: Piece| {
                    let voice = Arc::clone(&voice);
                    async move { voice.speak(&piece).await }
                };
                let mut audio = futures::stream::iter(rest).map(speak).buffered(PARALLEL);
                while let Some(result) = audio.next().await {
                    let failed = result.is_err();
                    if out.send(result).await.is_err() || failed {
                        break;
                    }
                }
            };
            tokio::join!(speaker, text);
        });
        Sound {
            name,
            pieces,
            task: task.abort_handle(),
        }
    }

    /// Stops what is being said. Returns whose message it was.
    pub fn skip(&self) -> Option<u64> {
        let mut state = self.state();
        let (id, user, _) = state.current.clone()?;
        state.skipped = Some(id);
        drop(state);
        self.changed.notify_one();
        Some(user)
    }

    /// Forgets what waits. What is being said goes on.
    pub fn clear(&self) -> usize {
        let mut state = self.state();
        let count = state.waiting.len();
        state.waiting.clear();
        count
    }

    /// Silence now: nothing that was written so far is heard any more.
    pub fn hush(&self) -> usize {
        let mut state = self.state();
        let count = state.waiting.len() + usize::from(state.current.is_some());
        state.waiting.clear();
        state.stopped = state.next;
        state.paused = false;
        drop(state);
        self.changed.notify_one();
        count
    }

    /// Takes back everything one person wrote.
    pub fn silence(&self, user: u64) -> usize {
        let mut state = self.state();
        let before = state.waiting.len();
        state.waiting.retain(|item| item.said.user != user);
        let mut count = before - state.waiting.len();
        if let Some((id, _, _)) = state
            .current
            .clone()
            .filter(|(_, speaker, _)| *speaker == user)
        {
            state.skipped = Some(id);
            count += 1;
        }
        self.prepare(&mut state);
        drop(state);
        self.changed.notify_one();
        count
    }

    /// Whether this changed anything.
    pub fn pause(&self, paused: bool) -> bool {
        let mut state = self.state();
        let changed = state.paused != paused;
        state.paused = paused;
        drop(state);
        self.changed.notify_one();
        changed
    }

    /// The current message and those that wait: who, and how they begin.
    pub fn queue(&self) -> (Option<Line>, Vec<Line>, bool) {
        let state = self.state();
        let waiting = state
            .waiting
            .iter()
            .map(|item| (item.said.user, item.said.preview.clone()))
            .collect();
        (
            state
                .current
                .clone()
                .map(|(_, user, preview)| (user, preview)),
            waiting,
            state.paused,
        )
    }

    /// Ends the worker. Nothing is heard afterwards.
    pub fn close(&self) {
        let mut state = self.state();
        state.waiting.clear();
        state.stopped = state.next;
        state.closed = true;
        drop(state);
        self.changed.notify_one();
    }

    async fn work(self: Arc<Self>, output: Arc<dyn Output>) {
        loop {
            let next = {
                let mut state = self.state();
                if state.closed {
                    return;
                }
                let item = if state.paused {
                    None
                } else {
                    state.waiting.pop_front()
                };
                if let Some(item) = &item {
                    state.current = Some((item.id, item.said.user, item.said.preview.clone()));
                    self.prepare(&mut state);
                }
                item
            };
            let Some(mut item) = next else {
                self.changed.notified().await;
                continue;
            };
            let heard = self.perform(&mut item, output.as_ref()).await;
            tracing::debug!(message = item.said.order, heard, "said a message");
            let mut state = self.state();
            state.current = None;
            if heard {
                state.last = Some(Heard {
                    user: item.said.author,
                    ended: self.started.elapsed().as_secs(),
                });
            }
        }
    }

    fn is_over(&self, id: u64) -> bool {
        let state = self.state();
        state.closed || id <= state.stopped || state.skipped == Some(id)
    }

    /// Says one message. Returns whether any of it was heard.
    async fn perform(&self, item: &mut Item, output: &dyn Output) -> bool {
        // It may have been cleared before its turn came to be prepared.
        let mut sound = match item.sound.take() {
            Some(sound) => sound,
            None => self.synthesize(&item.said),
        };
        let named = item.said.name.is_some() && {
            let state = self.state();
            let now = self.started.elapsed().as_secs();
            speaker::names(
                state.attribution,
                state.silence,
                state.last,
                item.said.author,
                now,
            )
        };
        let mut heard = false;
        // A name that cannot be said is no reason to lose the message.
        if named && let Some(Some(Ok(pcm))) = self.unless_over(item.id, sound.name.recv()).await {
            heard = match self.play(item, pcm, output, heard).await {
                Ok(heard) => heard,
                Err(error) => {
                    tracing::warn!(%error, "a name cannot be played");
                    false
                }
            };
        }
        while let Some(Some(result)) = self.unless_over(item.id, sound.pieces.recv()).await {
            let result = match result {
                Ok(pcm) => self.play(item, pcm, output, heard).await,
                Err(error) => Err(error.to_string()),
            };
            match result {
                Ok(played) => heard |= played,
                Err(error) => {
                    self.health
                        .failed
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    tracing::warn!(%error, "a message cannot be read aloud");
                    break;
                }
            }
        }
        heard
    }

    /// Waits for something, but not longer than the message is wanted.
    async fn unless_over<T>(&self, id: u64, wait: impl Future<Output = T>) -> Option<T> {
        let mut wait = std::pin::pin!(wait);
        loop {
            if self.is_over(id) {
                return None;
            }
            tokio::select! {
                value = &mut wait => return Some(value),
                () = self.changed.notified() => {}
            }
        }
    }

    /// Returns whether it was heard.
    async fn play(
        &self,
        item: &Item,
        pcm: Pcm,
        output: &dyn Output,
        heard: bool,
    ) -> Result<bool, String> {
        if self.is_over(item.id) {
            return Ok(false);
        }
        #[allow(clippy::cast_precision_loss)]
        let length = Duration::from_secs_f64(pcm.samples.len() as f64 / f64::from(pcm.rate.max(1)));
        let mut playing = output.play(pcm).await?;
        let mut latest = tokio::time::Instant::now() + length + PATIENCE;
        let wait = item.said.written.elapsed().as_millis();
        let mut paused = false;
        while !self.is_over(item.id) {
            let wanted = self.state().paused;
            if wanted != paused {
                playing.pause(wanted);
                paused = wanted;
                latest = tokio::time::Instant::now() + length + PATIENCE;
            }
            tokio::select! {
                result = playing.ended() => {
                    result?;
                    break;
                }
                // Without a voice connection nothing ends, and all would wait.
                () = tokio::time::sleep_until(latest), if !paused => {
                    return Err("the sound did not end in time".into());
                }
                () = self.changed.notified() => {}
            }
        }
        if !heard {
            self.health.heard(u64::try_from(wait).unwrap_or(u64::MAX));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use himeko_core::settings::{Gender, Speed};
    use himeko_core::text::language::Language;

    use super::*;

    /// Says a piece by its length; `slow` pieces take longer, `bad` ones fail.
    #[derive(Default)]
    struct Fake {
        running: Arc<AtomicUsize>,
        most: AtomicUsize,
    }

    struct Running(Arc<AtomicUsize>);
    impl Drop for Running {
        fn drop(&mut self) {
            self.0.fetch_sub(1, SeqCst);
        }
    }

    impl Voice for Fake {
        fn speak<'a>(&'a self, piece: &'a Piece) -> Future_<'a, Result<Pcm, Error>> {
            Box::pin(async move {
                self.most
                    .fetch_max(self.running.fetch_add(1, SeqCst) + 1, SeqCst);
                let _running = Running(Arc::clone(&self.running));
                let time = if piece.text.contains("slow") { 500 } else { 5 };
                tokio::time::sleep(Duration::from_millis(time)).await;
                if piece.text.contains("bad") {
                    return Err(Error::Status(500));
                }
                let number = piece.text.bytes().map(f32::from).sum();
                Ok(Pcm {
                    rate: 1,
                    samples: vec![number],
                })
            })
        }
    }

    #[derive(Default)]
    struct Speaker {
        heard: Mutex<Vec<f32>>,
        playing: Arc<AtomicUsize>,
        refuses: std::sync::atomic::AtomicBool,
        stuck: std::sync::atomic::AtomicBool,
    }

    struct Sounding {
        ends: tokio::time::Instant,
        paused: Mutex<Option<tokio::time::Instant>>,
        refused: bool,
        _count: Running,
    }

    impl Playing for Sounding {
        fn ended(&mut self) -> Future_<'_, Result<(), String>> {
            Box::pin(async {
                if self.refused {
                    return Err("refused".to_owned());
                }
                if self.paused.lock().unwrap().is_some() {
                    return std::future::pending().await;
                }
                tokio::time::sleep_until(self.ends).await;
                Ok(())
            })
        }

        fn pause(&self, paused: bool) {
            *self.paused.lock().unwrap() = paused.then(tokio::time::Instant::now);
        }
    }

    impl Output for Speaker {
        fn play(&self, pcm: Pcm) -> Future_<'_, Result<Box<dyn Playing>, String>> {
            Box::pin(async move {
                assert_eq!(self.playing.fetch_add(1, SeqCst), 0, "two sounds at once");
                self.heard.lock().unwrap().push(pcm.samples[0]);
                Ok(Box::new(Sounding {
                    ends: tokio::time::Instant::now()
                        + if self.stuck.swap(false, SeqCst) {
                            Duration::from_secs(86_400)
                        } else {
                            Duration::from_millis(100)
                        },
                    paused: Mutex::default(),
                    refused: self.refuses.load(SeqCst),
                    _count: Running(Arc::clone(&self.playing)),
                }) as Box<dyn Playing>)
            })
        }
    }

    fn piece(text: &str) -> Piece {
        Piece {
            text: text.into(),
            language: Language::English,
            gender: Gender::Female,
            speed: Speed::default(),
        }
    }

    fn said(user: u64, texts: &[&str]) -> Said {
        static ORDER: AtomicUsize = AtomicUsize::new(1);
        Said {
            order: ORDER.fetch_add(1, SeqCst) as u64,
            user,
            author: user,
            preview: texts.concat(),
            pieces: texts.iter().map(|text| piece(text)).collect(),
            name: Some(piece(&format!("name{user}"))),
            written: Instant::now(),
        }
    }

    fn sum(text: &str) -> f32 {
        text.bytes().map(f32::from).sum()
    }

    struct Room {
        session: Arc<Session>,
        speaker: Arc<Speaker>,
        voice: Arc<Fake>,
        health: Arc<Health>,
    }

    fn room(attribution: Attribution) -> Room {
        let (voice, speaker, health) = (
            Arc::<Fake>::default(),
            Arc::<Speaker>::default(),
            Arc::<Health>::default(),
        );
        let session = Session::start(voice.clone(), speaker.clone(), health.clone());
        session.attribute(attribution, 30);
        Room {
            session,
            speaker,
            voice,
            health,
        }
    }

    impl Room {
        async fn heard(&self, after: u64) -> Vec<f32> {
            tokio::time::sleep(Duration::from_millis(after)).await;
            self.speaker.heard.lock().unwrap().clone()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_sound_that_never_ends_does_not_hold_up_the_rest() {
        let room = room(Attribution::Disabled);
        room.speaker.stuck.store(true, SeqCst);
        room.session.say(said(1, &["first"])).unwrap();
        room.session.say(said(1, &["second"])).unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
        let heard = room.speaker.heard.lock().unwrap().clone();
        assert_eq!(heard, [sum("first"), sum("second")]);
    }

    #[tokio::test(start_paused = true)]
    async fn messages_keep_their_order_even_if_the_first_is_slow() {
        let room = room(Attribution::Disabled);
        room.session.say(said(1, &["slow", "b"])).unwrap();
        room.session.say(said(2, &["c"])).unwrap();
        room.session.say(said(1, &["bad"])).unwrap();
        room.session.say(said(1, &["d"])).unwrap();
        assert_eq!(room.heard(5000).await, ["slow", "b", "c", "d"].map(sum));
        assert_eq!(room.health.failed.load(SeqCst), 1);
        assert_eq!(room.health.played.load(SeqCst), 3);
        assert_eq!(room.voice.running.load(SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn messages_that_arrive_late_are_said_in_the_order_they_were_written() {
        let room = room(Attribution::Disabled);
        let (first, second, third) = (said(1, &["a"]), said(1, &["b"]), said(1, &["c"]));
        room.session.say(first).unwrap();
        room.heard(50).await;
        room.session.say(third).unwrap();
        room.session.say(second).unwrap();
        assert_eq!(room.heard(3000).await, ["a", "b", "c"].map(sum));
    }

    #[tokio::test(start_paused = true)]
    async fn a_sound_that_cannot_be_played_does_not_count_as_heard() {
        let room = room(Attribution::Disabled);
        room.speaker.refuses.store(true, SeqCst);
        room.session.say(said(1, &["a", "b"])).unwrap();
        room.heard(1000).await;
        assert_eq!(room.health.played.load(SeqCst), 0);
        assert_eq!(room.health.failed.load(SeqCst), 1);
        assert!(room.health.waits.lock().unwrap().is_empty());
        room.speaker.refuses.store(false, SeqCst);
        room.session.say(said(1, &["c"])).unwrap();
        room.heard(1000).await;
        assert_eq!(room.health.played.load(SeqCst), 1);
    }

    /// Message 1457000000000000000 was written at this time.
    #[tokio::test(start_paused = true)]
    async fn a_text_for_say_takes_its_turn_between_messages() {
        let room = room(Attribution::Disabled);
        let id = 1_457_000_000_000_000_000_u64;
        let time = (id >> 22) + 1_420_070_400_000;
        for (order, text) in [
            (id, "a"),
            (order_at(time + 1000), "said"),
            (id + (2000 << 22), "c"),
            (id + (3000 << 22), "d"),
        ] {
            let said = Said {
                order,
                ..said(1, &[text])
            };
            room.session.say(said).unwrap();
        }
        assert_eq!(room.heard(5000).await, ["a", "said", "c", "d"].map(sum));
    }

    #[tokio::test(start_paused = true)]
    async fn hush_stops_everything_at_once_and_later_messages_are_heard() {
        let room = room(Attribution::Disabled);
        for text in ["a", "slow", "c", "d"] {
            room.session.say(said(1, &[text, "x"])).unwrap();
        }
        assert_eq!(room.heard(50).await, [sum("a")]);
        assert_eq!(room.session.hush(), 4);
        assert_eq!(room.heard(5).await, [sum("a")]);
        assert_eq!(
            (
                room.speaker.playing.load(SeqCst),
                room.voice.running.load(SeqCst)
            ),
            (0, 0)
        );
        room.session.say(said(1, &["e"])).unwrap();
        assert_eq!(room.heard(3000).await, [sum("a"), sum("e")]);
    }

    #[tokio::test(start_paused = true)]
    async fn skip_ends_one_message_and_clear_spares_the_current_one() {
        let room = room(Attribution::Disabled);
        room.session.say(said(1, &["a", "b"])).unwrap();
        room.session.say(said(2, &["c"])).unwrap();
        room.session.say(said(3, &["d"])).unwrap();
        room.heard(50).await;
        assert_eq!(room.session.skip(), Some(1));
        assert_eq!(room.heard(50).await, [sum("a"), sum("c")]);
        assert_eq!(room.session.clear(), 1);
        assert_eq!(room.heard(3000).await, [sum("a"), sum("c")]);
        assert_eq!(room.session.skip(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn silencing_one_person_leaves_the_others() {
        let room = room(Attribution::Disabled);
        room.session.say(said(1, &["a", "a2"])).unwrap();
        room.session.say(said(2, &["b"])).unwrap();
        room.session.say(said(1, &["c"])).unwrap();
        room.heard(50).await;
        assert_eq!(room.session.silence(1), 2);
        assert_eq!(room.heard(3000).await, [sum("a"), sum("b")]);
    }

    #[tokio::test(start_paused = true)]
    async fn names_follow_what_was_really_heard() {
        let room = room(Attribution::OnChange);
        room.session.say(said(1, &["a"])).unwrap();
        room.session.say(said(1, &["b"])).unwrap();
        room.session.say(said(2, &["bad"])).unwrap();
        room.session.say(said(1, &["c"])).unwrap();
        // The name of the second speaker is heard, so the first is named again.
        let expected = ["name1", "a", "b", "name2", "name1", "c"].map(sum);
        assert_eq!(room.heard(5000).await, expected);
        room.session.say(said(2, &["slow"])).unwrap();
        room.heard(1).await;
        room.session.hush();
        room.session.say(said(1, &["d"])).unwrap();
        // Nothing of the cancelled message was heard: no new name.
        let mut expected = expected.to_vec();
        expected.push(sum("d"));
        assert_eq!(room.heard(3000).await, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn the_author_is_named_and_not_who_asked() {
        let room = room(Attribution::OnChange);
        room.session.say(said(1, &["a"])).unwrap();
        let theirs = Said {
            author: 2,
            name: Some(piece("name2")),
            ..said(1, &["b"])
        };
        room.session.say(theirs).unwrap();
        room.session.say(said(1, &["c"])).unwrap();
        let expected = ["name1", "a", "name2", "b", "name1", "c"].map(sum);
        assert_eq!(room.heard(5000).await, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn pausing_holds_the_sound_and_the_queue() {
        let room = room(Attribution::Disabled);
        room.session.say(said(1, &["a"])).unwrap();
        room.session.say(said(1, &["b"])).unwrap();
        room.heard(50).await;
        assert!(room.session.pause(true) && !room.session.pause(true));
        assert_eq!(room.heard(5000).await, [sum("a")]);
        assert!(room.session.queue().2);
        room.session.pause(false);
        assert_eq!(room.heard(3000).await, [sum("a"), sum("b")]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_queue_and_the_requests_are_bounded() {
        let room = room(Attribution::Disabled);
        let many = ["slow"; 20];
        let accepted = (0..80)
            .filter(|_| room.session.say(said(1, &many)).is_ok())
            .count();
        assert!(
            (LONGEST_QUEUE..=LONGEST_QUEUE + 1).contains(&accepted),
            "{accepted}"
        );
        room.heard(400).await;
        // Names count as one more request each.
        assert!(
            room.voice.most.load(SeqCst) <= (AHEAD + 1) * (PARALLEL + 1),
            "{}",
            room.voice.most.load(SeqCst)
        );
        room.session.close();
        room.heard(5).await;
        assert_eq!(
            (
                room.speaker.playing.load(SeqCst),
                room.voice.running.load(SeqCst)
            ),
            (0, 0)
        );
        assert_eq!(room.session.say(said(1, &["z"])), Err(Full));
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_fills_the_queue_for_everybody_else() {
        let room = room(Attribution::Disabled);
        for _ in 0..200 {
            let _ = room.session.say(said(1, &["slow"]));
        }
        for user in 2..=11 {
            for _ in 0..2 {
                assert_eq!(room.session.say(said(user, &["x"])), Ok(()), "{user}");
            }
        }
        let (_, waiting, _) = room.session.queue();
        assert_eq!(waiting.len(), LONGEST_QUEUE);
        assert_eq!(waiting.iter().filter(|(user, _)| *user != 1).count(), 20);
        room.session.close();
    }
}
