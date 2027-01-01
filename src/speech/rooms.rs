//! The voice channels Himeko is in, and which messages are read there.
//!
//! A bot account can be in one voice channel of a server. Further accounts
//! take further channels; only the main one, number 0, gets messages and
//! commands, so what is asked about people and channels always goes to it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use himeko_core::flood::{Limits, Verdict, Watch};
use himeko_core::policy::{Feature, Level, Request};
use himeko_core::sanction::Record;
use himeko_core::settings::{Attribution, Input, Locale, ServerSettings, SpeechSettings};
use himeko_core::text::filter::{self, Attachment, Source};
use himeko_core::text::language::Router;
use himeko_core::{prefix, text};
use himeko_store::Place;
use serenity::all::{
    ChannelId, Context, CreateAllowedMentions, CreateMessage, Guild, GuildId, Message, UserId,
};
use serenity::async_trait;
use songbird::events::context_data::DisconnectReason;
use songbird::input::RawAdapter;
use songbird::model::CloseCode;
use songbird::tracks::{PlayMode, Track, TrackHandle};
use songbird::{CoreEvent, Event, EventContext, EventHandler, TrackEvent};
use tokio::sync::oneshot;

use super::audio::Pcm;
use super::provider::{Error, Piece, Synthesizer};
use super::session::{Future_, Health, Output, Playing, Said, Session, Voice};
use crate::app::App;

/// The longest message in any case, in characters.
const SAFETY_LIMIT: usize = 4000;
/// Requests for one message.
const MOST_PIECES: usize = 48;

pub const REQUEST: Request<'static> = Request {
    feature: Feature::Speech,
    command: "speak",
    level: Level::Everyone,
};

/// One bot account in one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Seat {
    pub server: GuildId,
    pub account: u8,
}

/// The account for which there is work in a server.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// This one is in the channel already.
    Here(u8),
    /// This one is free.
    Free(u8),
    /// This one is elsewhere but may be called away.
    Away(u8),
    /// Somebody is being answered right now; ask again soon.
    Wait,
    /// All are with others, in these channels.
    Busy(Vec<u64>),
    /// No account is connected.
    Nobody,
}

/// What an account of a server is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Free,
    /// On its way to a channel.
    Coming(u64),
    In {
        channel: u64,
        /// Whether whoever asks may call it away.
        movable: bool,
    },
}

/// Which account goes to a channel: the one there, else the first free one,
/// else the first that may be called away.
pub fn choose(accounts: &[(u8, Standing)], channel: u64) -> Choice {
    let first = |wanted: &dyn Fn(Standing) -> bool| {
        let found = accounts.iter().find(|(_, standing)| wanted(*standing));
        found.map(|(account, _)| *account)
    };
    if let Some(account) =
        first(&|standing| matches!(standing, Standing::In { channel: at, .. } if at == channel))
    {
        return Choice::Here(account);
    }
    if first(&|standing| standing == Standing::Coming(channel)).is_some() {
        return Choice::Wait;
    }
    if let Some(account) = first(&|standing| standing == Standing::Free) {
        return Choice::Free(account);
    }
    if let Some(account) = first(&|standing| matches!(standing, Standing::In { movable: true, .. }))
    {
        return Choice::Away(account);
    }
    if first(&|standing| matches!(standing, Standing::Coming(_))).is_some() {
        return Choice::Wait;
    }
    if accounts.is_empty() {
        return Choice::Nobody;
    }
    Choice::Busy(
        accounts
            .iter()
            .filter_map(|(_, standing)| match standing {
                Standing::In { channel, .. } => Some(*channel),
                _ => None,
            })
            .collect(),
    )
}

/// Keeps an account for whoever chose it, until it has arrived or failed.
pub struct Reserved<'a> {
    speech: &'a Speech,
    pub seat: Seat,
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        lock(&self.speech.coming).remove(&self.seat);
    }
}

#[derive(Clone)]
pub struct Room {
    pub session: Arc<Session>,
    /// Who called Himeko in.
    pub owner: u64,
    pub channel: u64,
    /// Where it was called from; news about the session go there.
    pub text: u64,
    /// Since when nobody is there.
    pub(super) deserted: Option<Instant>,
    /// The connection broke and she is trying to return.
    pub lost: bool,
}

pub struct Speech {
    pub synthesizer: Arc<Synthesizer>,
    pub health: Arc<Health>,
    router: Arc<Router>,
    /// The connection of every account that has been ready.
    accounts: Mutex<BTreeMap<u8, Context>>,
    rooms: Mutex<BTreeMap<Seat, Room>>,
    /// Accounts that were chosen, and for which channel.
    coming: Mutex<HashMap<Seat, u64>>,
    /// Where Discord showed her while there was no room yet: somebody may drag
    /// her elsewhere before she has arrived. Only used while `rooms` is locked.
    arriving: Mutex<HashMap<Seat, u64>>,
    /// One account joins and leaves one server one after another.
    moving: Mutex<HashMap<Seat, Arc<tokio::sync::Mutex<()>>>>,
    watches: Mutex<HashMap<(u64, u64), Watch>>,
    sanctions: Mutex<HashMap<u64, Record>>,
    prefixes: Mutex<HashMap<u64, BTreeSet<String>>>,
    learner: Mutex<prefix::Learner>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Voice for Synthesizer {
    fn speak<'a>(&'a self, piece: &'a Piece) -> Future_<'a, Result<Pcm, Error>> {
        Box::pin(self.speak(piece))
    }
}

struct Channel(Arc<tokio::sync::Mutex<songbird::Call>>);

struct Sounding {
    handle: TrackHandle,
    ended: Option<oneshot::Receiver<Result<(), String>>>,
}

impl Drop for Sounding {
    fn drop(&mut self) {
        // It fails only if the sound has ended already.
        let _ = self.handle.stop();
    }
}

impl Playing for Sounding {
    fn ended(&mut self) -> Future_<'_, Result<(), String>> {
        Box::pin(async {
            let Some(ended) = &mut self.ended else {
                return Ok(());
            };
            // Nothing is told if the whole connection goes away.
            let result = ended.await.unwrap_or(Ok(()));
            self.ended = None;
            result
        })
    }

    fn pause(&self, paused: bool) {
        let _ = if paused {
            self.handle.pause()
        } else {
            self.handle.play()
        };
    }
}

struct Tell(Mutex<Option<oneshot::Sender<Result<(), String>>>>);

#[async_trait]
impl EventHandler for Tell {
    async fn act(&self, context: &EventContext<'_>) -> Option<Event> {
        // Songbird also reports an end for what failed, and does so first.
        let result = match context {
            EventContext::Track([(state, _), ..]) => match &state.playing {
                PlayMode::Errored(error) => Err(error.to_string()),
                _ => Ok(()),
            },
            _ => Ok(()),
        };
        if let Some(tell) = lock(&self.0).take() {
            let _ = tell.send(result);
        }
        Some(Event::Cancel)
    }
}

impl Output for Channel {
    fn play(&self, pcm: Pcm) -> Future_<'_, Result<Box<dyn Playing>, String>> {
        Box::pin(async move {
            let (tell, ended) = oneshot::channel();
            let track = Track::new(RawAdapter::new(Cursor::new(pcm.bytes()), pcm.rate, 1).into());
            let handle = self.0.lock().await.play(track);
            // Sent when the track ends, and also when it cannot be played.
            let tell = Arc::new(Tell(Mutex::new(Some(tell))));
            handle
                .add_event(Event::Track(TrackEvent::End), Shared(Arc::clone(&tell)))
                .map_err(|e| e.to_string())?;
            handle
                .add_event(Event::Track(TrackEvent::Error), Shared(tell))
                .map_err(|e| e.to_string())?;
            Ok(Box::new(Sounding {
                handle,
                ended: Some(ended),
            }) as Box<dyn Playing>)
        })
    }
}

struct Shared(Arc<Tell>);

#[async_trait]
impl EventHandler for Shared {
    async fn act(&self, context: &EventContext<'_>) -> Option<Event> {
        self.0.act(context).await
    }
}

/// Follows who answers whom, message by message in the order they were written.
/// Returns a prefix that became certain.
pub fn learn(learner: &mut prefix::Learner, server: u64, message: &Message) -> Option<String> {
    let (channel, at) = (message.channel_id.get(), message.timestamp.unix_timestamp());
    if !message.author.bot {
        learner.wrote(
            channel,
            message.id.get(),
            message.author.id.get(),
            &message.content,
            at,
        );
        return None;
    }
    if message.webhook_id.is_some() {
        return None;
    }
    let bot = message.author.id.get();
    match &message.referenced_message {
        Some(asked) if asked.author.bot => None,
        Some(asked) => learner.answered(server, bot, asked.id.get(), &asked.content),
        None => learner.followed(server, channel, bot, at),
    }
}

/// Follows one voice connection.
struct ConnectionWatch {
    app: Weak<App>,
    context: Context,
    seat: Seat,
    session: Weak<Session>,
}

#[async_trait]
impl EventHandler for ConnectionWatch {
    async fn act(&self, context: &EventContext<'_>) -> Option<Event> {
        let EventContext::DriverDisconnect(data) = context else {
            return None;
        };
        // Discord uses the same code for being taken out and for a session it
        // gave up, so the voice state decides which it was.
        let removed = matches!(
            data.reason,
            Some(DisconnectReason::WsClosed(Some(CloseCode::Disconnected)))
        );
        let expected = matches!(
            data.reason,
            None | Some(DisconnectReason::Requested | DisconnectReason::AttemptDiscarded)
        );
        let Seat { server, account } = self.seat;
        tracing::info!(%server, account, reason = ?data.reason, "voice connection closed");
        if removed {
            tokio::time::sleep(Duration::from_secs(2)).await;
            own_channel(&self.context, server)?;
        }
        // An attempt to return that fails is reported here as well.
        if !expected
            && let (Some(app), Some(session)) = (self.app.upgrade(), self.session.upgrade())
            && app.speech.set_lost(self.seat, &session, true)
        {
            tracing::warn!(%server, account, reason = ?data.reason, "voice connection lost");
            tokio::spawn(rejoin(app, self.context.clone(), self.seat, session));
        }
        None
    }
}

/// Where Discord says that the account of this connection is.
pub fn own_channel(context: &Context, server: GuildId) -> Option<ChannelId> {
    let me = context.cache.current_user().id;
    let guild = context.cache.guild(server)?;
    guild.voice_states.get(&me)?.channel_id
}

/// Waits until Discord confirms that Himeko left. The confirmation would
/// otherwise end the next attempt to join.
async fn gone(context: &Context, server: GuildId) {
    for _ in 0..20 {
        if own_channel(context, server).is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Seconds before each attempt.
const BACKOFF: [u64; 5] = [1, 3, 10, 30, 60];

async fn rejoin(app: Arc<App>, context: Context, seat: Seat, session: Arc<Session>) {
    let server = seat.server;
    let still = |app: &App| {
        app.speech
            .room(seat)
            .filter(|room| Arc::ptr_eq(&room.session, &session))
    };
    let Some(channel) = still(&app).map(|room| room.channel) else {
        return;
    };
    let (wanted, always) = match app.server(server.get()).await {
        Ok(settings) => {
            let stays = settings.speech.stays(channel);
            (settings.speech.rejoin || stays, stays)
        }
        Err(_) => (false, false),
    };
    // Whoever wants her to stay does not want her to give up either.
    let later = std::iter::repeat(300).take_while(|_| always);
    for wait in BACKOFF.into_iter().chain(later) {
        if !wanted {
            break;
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let _moving = app.speech.moving(seat).lock_owned().await;
        let (Some(room), Some(songbird)) = (still(&app), songbird::get(&context).await) else {
            return;
        };
        let joining = songbird.join(server, ChannelId::new(room.channel));
        match tokio::time::timeout(JOINING, joining).await {
            Ok(Ok(_)) => {
                tracing::info!(%server, "voice connection restored");
                app.speech.set_lost(seat, &session, false);
                return;
            }
            Err(_) => tracing::warn!(%server, "the voice server does not answer yet"),
            Ok(Err(error)) => {
                tracing::warn!(%server, %error, "cannot return to the voice channel yet")
            }
        }
        // Three attempts failed: this takes longer.
        if wait == 10 {
            let locale = language(&app, server).await;
            app.speech
                .tell(room.text, &lost(locale, room.channel))
                .await;
        }
    }
    if let Some(room) = still(&app) {
        app.speech.leave(&app, seat).await;
        let text = language(&app, server).await.pick(
            "Mình bị mất kết nối thoại và không vào lại được. Gọi mình lại bằng `/join` nhé.",
            "I lost the voice connection and could not return. Call me again with `/join`.",
        );
        app.speech.tell(room.text, text).await;
    }
}

async fn language(app: &App, server: GuildId) -> Locale {
    let settings = app.server(server.get()).await.ok();
    settings
        .and_then(|settings| settings.locale)
        .unwrap_or_default()
}

pub fn lost(locale: Locale, channel: u64) -> String {
    match locale {
        Locale::Vi => format!(
            "Mình đang mất kết nối thoại và đang thử vào lại <#{channel}>. Tin mới sẽ được đọc khi có kết nối."
        ),
        Locale::En => format!(
            "I lost the voice connection and am trying to return to <#{channel}>. New messages will be read once I am connected."
        ),
    }
}

fn deserted(locale: Locale, channel: u64) -> String {
    match locale {
        Locale::Vi => format!(
            "<#{channel}> không còn ai nên mình rời rồi nhé. Gọi mình lại bằng `/join`, hoặc nhờ quản lý bật `/247` để mình ở lại luôn."
        ),
        Locale::En => format!(
            "Nobody is left in <#{channel}>, so I have gone. Call me back with `/join`, or ask a manager to switch on `/247` to keep me there."
        ),
    }
}

async fn tell(context: &Context, channel: u64, text: &str) {
    let message = CreateMessage::new()
        .content(text)
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(error) = ChannelId::new(channel)
        .send_message(&context.http, message)
        .await
    {
        tracing::debug!(%error, "cannot write to the text channel of a session");
    }
}

/// Prefixes of a server after which nothing is learned any more.
const MOST_LEARNED: usize = 30;
/// Songbird tries several times, each up to ten seconds.
const JOINING: Duration = Duration::from_secs(20);

/// How long a channel may be empty before she leaves it.
const DESERTED: Duration = Duration::from_secs(60);

/// Whether she returns to a voice channel after a restart.
fn returns(speech: &SpeechSettings, channel: u64, enabled: bool, people: usize) -> bool {
    enabled && (speech.stays(channel) || speech.rejoin && people > 0)
}

/// Why Himeko did not get into a channel.
#[derive(Debug, thiserror::Error)]
pub enum NotJoined {
    #[error("the voice server did not answer in time")]
    Late,
    #[error("{0}")]
    Refused(String),
}

/// Why a text is not read.
#[derive(Debug, PartialEq, Eq)]
pub enum Unheard {
    Nothing,
    TooLong {
        characters: usize,
        limit: usize,
    },
    /// It would take too many requests.
    TooMixed,
    Full,
}

impl Unheard {
    pub fn text(&self, locale: Locale) -> String {
        match self {
            Self::Nothing => locale
                .pick("Không có gì để đọc cả.", "There is nothing to read.")
                .to_owned(),
            Self::TooLong { characters, limit } => match locale {
                Locale::Vi => {
                    format!("Tin dài {characters} ký tự, quá giới hạn {limit} nên mình không đọc.")
                }
                Locale::En => format!(
                    "The message has {characters} characters; the limit is {limit}, so I did not read it."
                ),
            },
            Self::TooMixed => locale
                .pick(
                    "Tin này đổi qua lại giữa các ngôn ngữ quá nhiều lần nên mình không đọc. Bạn tách ra vài tin nhé.",
                    "This message switches between languages too often, so I did not read it. Please split it up.",
                )
                .to_owned(),
            Self::Full => locale
                .pick("Hàng đợi đang đầy.", "The queue is full.")
                .to_owned(),
        }
    }
}

/// Something to be said by somebody.
pub struct Request_<'a> {
    pub server: GuildId,
    /// Who wants it read, with their own voice.
    pub user: u64,
    /// Whose words they are, and what they are called there.
    pub author: u64,
    pub name: &'a str,
    pub order: u64,
    pub text: String,
    pub written: Instant,
}

impl Speech {
    pub fn new(
        synthesizer: Synthesizer,
        sanctions: Vec<(u64, Record)>,
        prefixes: Vec<(u64, u64, String)>,
    ) -> Self {
        let mut by_server: HashMap<u64, BTreeSet<String>> = HashMap::new();
        for (server, _, prefix) in prefixes {
            by_server.entry(server).or_default().insert(prefix);
        }
        Self {
            synthesizer: Arc::new(synthesizer),
            health: Arc::default(),
            router: Arc::default(),
            accounts: Mutex::default(),
            rooms: Mutex::default(),
            coming: Mutex::default(),
            arriving: Mutex::default(),
            moving: Mutex::default(),
            watches: Mutex::default(),
            sanctions: Mutex::new(sanctions.into_iter().collect()),
            prefixes: Mutex::new(by_server),
            learner: Mutex::default(),
        }
    }

    /// A connection that is ready. The latest one of an account counts.
    pub fn attend(&self, account: u8, context: Context) {
        lock(&self.accounts).insert(account, context);
    }

    pub fn context(&self, account: u8) -> Option<Context> {
        lock(&self.accounts).get(&account).cloned()
    }

    /// The accounts that are connected and in a server.
    pub fn members(&self, server: GuildId) -> Vec<(u8, UserId)> {
        lock(&self.accounts)
            .iter()
            .filter(|(_, context)| context.cache.guild(server).is_some())
            .map(|(account, context)| (*account, context.cache.current_user().id))
            .collect()
    }

    async fn tell(&self, channel: u64, text: &str) {
        if let Some(context) = self.context(0) {
            tell(&context, channel, text).await;
        }
    }

    pub fn room(&self, seat: Seat) -> Option<Room> {
        lock(&self.rooms).get(&seat).cloned()
    }

    pub fn rooms(&self) -> Vec<(Seat, Room)> {
        lock(&self.rooms)
            .iter()
            .map(|(seat, room)| (*seat, room.clone()))
            .collect()
    }

    pub fn rooms_in(&self, server: GuildId) -> Vec<Room> {
        self.seats(server)
            .into_iter()
            .map(|(_, room)| room)
            .collect()
    }

    pub fn seats(&self, server: GuildId) -> Vec<(Seat, Room)> {
        let mut rooms = self.rooms();
        rooms.retain(|(seat, _)| seat.server == server);
        rooms
    }

    pub fn is_in(&self, server: GuildId) -> bool {
        lock(&self.rooms).keys().any(|seat| seat.server == server)
    }

    /// The room somebody means: where they sit, else the only one, else the
    /// only one they called Himeko into.
    pub fn meant(&self, server: GuildId, sits: Option<u64>, user: u64) -> Option<(Seat, Room)> {
        let mut rooms = self.seats(server);
        if let Some(at) = rooms
            .iter()
            .position(|(_, room)| sits == Some(room.channel))
        {
            return Some(rooms.swap_remove(at));
        }
        if rooms.len() > 1 {
            rooms.retain(|(_, room)| room.owner == user);
        }
        if rooms.len() == 1 { rooms.pop() } else { None }
    }

    /// Returns whether that is new. Only then somebody has to act on it.
    fn set_lost(&self, seat: Seat, session: &Arc<Session>, lost: bool) -> bool {
        lock(&self.rooms)
            .get_mut(&seat)
            .filter(|room| Arc::ptr_eq(&room.session, session))
            .is_some_and(|room| std::mem::replace(&mut room.lost, lost) != lost)
    }

    pub fn moving(&self, seat: Seat) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock(&self.moving).entry(seat).or_default())
    }

    /// Chooses an account for a channel and keeps it. `movable` tells whether
    /// whoever asks may call her away from a room, `able` whether an account
    /// may enter the channel. If none may, one tries it anyway, so that Discord
    /// has the last word.
    pub fn reserve(
        &self,
        server: GuildId,
        channel: u64,
        without: &[u8],
        movable: impl Fn(&Room) -> bool,
        able: impl Fn(UserId) -> bool,
    ) -> (Choice, Option<Reserved<'_>>) {
        let members = self.members(server);
        let mut coming = lock(&self.coming);
        let rooms = lock(&self.rooms);
        let standing = |account: u8| {
            let seat = Seat { server, account };
            if let Some(room) = rooms.get(&seat) {
                return Standing::In {
                    channel: room.channel,
                    movable: movable(room) && !coming.contains_key(&seat),
                };
            }
            coming
                .get(&seat)
                .map_or(Standing::Free, |channel| Standing::Coming(*channel))
        };
        let all: Vec<(u8, Standing, bool)> = members
            .into_iter()
            .filter(|(account, _)| !without.contains(account))
            .map(|(account, user)| (account, standing(account), able(user)))
            .collect();
        let list = |only_able: bool| -> Vec<(u8, Standing)> {
            all.iter()
                .filter(|(_, standing, able)| *able || !only_able || *standing != Standing::Free)
                .map(|(account, standing, _)| (*account, *standing))
                .collect()
        };
        let mut choice = choose(&list(true), channel);
        if matches!(choice, Choice::Busy(_) | Choice::Nobody) {
            choice = choose(&list(false), channel);
        }
        let reserved = match choice {
            Choice::Free(account) | Choice::Away(account) => {
                let seat = Seat { server, account };
                coming.insert(seat, channel);
                Some(Reserved { speech: self, seat })
            }
            _ => None,
        };
        (choice, reserved)
    }

    /// Joins or moves, and returns where she really is. A new session starts
    /// with an empty queue. Callers hold the seat's `moving` lock.
    pub async fn join(
        &self,
        app: &Arc<App>,
        seat: Seat,
        channel: ChannelId,
        owner: u64,
        text: u64,
    ) -> Result<ChannelId, NotJoined> {
        let Seat { server, account } = seat;
        let context = self
            .context(account)
            .ok_or_else(|| NotJoined::Refused("the account is not connected".into()))?;
        let songbird = songbird::get(&context)
            .await
            .ok_or_else(|| NotJoined::Refused("songbird is not registered".into()))?;
        if let Some(old) = lock(&self.rooms).remove(&seat) {
            old.session.close();
        }
        lock(&self.arriving).remove(&seat);
        let joining = tokio::time::timeout(JOINING, songbird.join(server, channel)).await;
        let call = match joining {
            Ok(Ok(call)) => call,
            failed => {
                // A half-open call would block the next attempt.
                let _ = songbird.remove(server).await;
                gone(&context, server).await;
                return Err(match failed {
                    Ok(Err(error)) if !error.to_string().contains("timed out") => {
                        NotJoined::Refused(error.to_string())
                    }
                    _ => NotJoined::Late,
                });
            }
        };
        let session = Session::start(
            Arc::clone(&self.synthesizer) as Arc<dyn Voice>,
            Arc::new(Channel(Arc::clone(&call))),
            Arc::clone(&self.health),
        );
        {
            let mut call = call.lock().await;
            // Himeko never listens.
            if let Err(error) = call.deafen(true).await {
                tracing::debug!(%error, "cannot deafen");
            }
            call.remove_all_global_events();
            let watch = ConnectionWatch {
                app: Arc::downgrade(app),
                context: context.clone(),
                seat,
                session: Arc::downgrade(&session),
            };
            call.add_global_event(CoreEvent::DriverDisconnect.into(), watch);
        }
        let channel = {
            let mut rooms = lock(&self.rooms);
            let shown = lock(&self.arriving).remove(&seat);
            let channel = shown.map_or(channel, ChannelId::new);
            let room = Room {
                session,
                owner,
                channel: channel.get(),
                text,
                deserted: None,
                lost: false,
            };
            rooms.insert(seat, room);
            channel
        };
        let place = Place {
            channel: channel.get(),
            owner,
            text,
        };
        if let Err(error) = app.store.keep_place(server.get(), account, place).await {
            tracing::warn!(%server, %error, "cannot remember the voice channel");
        }
        tracing::info!(%server, account, %channel, "joined a voice channel");
        // Everybody may have left in the meantime.
        let app = Arc::clone(app);
        tokio::spawn(async move { app.speech.look_at(&app, seat).await });
        Ok(channel)
    }

    /// Leaves for good: she does not return after a restart either. Tells
    /// whether there was a session.
    pub async fn leave(&self, app: &App, seat: Seat) -> bool {
        let Seat { server, account } = seat;
        if let Err(error) = app.store.forget_place(server.get(), account).await {
            tracing::warn!(%server, %error, "cannot forget the voice channel");
        }
        let room = lock(&self.rooms).remove(&seat);
        if let Some(room) = &room {
            room.session.close();
        }
        if let Some(context) = self.context(account)
            && let Some(songbird) = songbird::get(&context).await
            && songbird.get(server).is_some()
        {
            if let Err(error) = songbird.remove(server).await {
                tracing::warn!(%error, "cannot leave cleanly");
            }
            gone(&context, server).await;
        }
        room.is_some()
    }

    /// The account was taken out of the server. Without the main one nobody
    /// hears what is written there, so the others leave as well.
    pub async fn removed(&self, app: &App, server: GuildId, account: u8) {
        for (seat, _) in self.seats(server) {
            if account == 0 || seat.account == account {
                let _moving = self.moving(seat).lock_owned().await;
                self.leave(app, seat).await;
                tracing::info!(%server, account = seat.account, "is no longer in the server");
            }
        }
    }

    /// The server switched speech off, so nothing more is read.
    pub async fn switched_off(&self, app: &App, server: GuildId) {
        for (account, _) in self.members(server) {
            let seat = Seat { server, account };
            let _moving = self.moving(seat).lock_owned().await;
            self.leave(app, seat).await;
        }
    }

    /// After a restart: back to where she was, if somebody is there or she is
    /// to stay anyway.
    pub async fn come_back(&self, app: &Arc<App>, seat: Seat) {
        let Seat { server, account } = seat;
        let waits = std::iter::once(0)
            .chain(BACKOFF)
            .chain(std::iter::repeat(300));
        for (attempt, wait) in waits.enumerate() {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let _moving = self.moving(seat).lock_owned().await;
            if self.room(seat).is_some() {
                return;
            }
            let (place, settings) = match tokio::try_join!(
                app.store.place(server.get(), account),
                app.server(server.get())
            ) {
                Ok(found) => found,
                Err(error) => {
                    tracing::error!(%server, %error, "cannot read where to return to");
                    return;
                }
            };
            let Some(place) = place else {
                break;
            };
            // Only whoever is to stay goes on trying.
            if attempt > BACKOFF.len() && !settings.speech.stays(place.channel) {
                break;
            }
            // Only the main account knows who is there, and it may come later.
            let wanted = self.context(0).and_then(|main| {
                let guild = main.cache.guild(server)?;
                Some(
                    guild.channels.contains_key(&place.channel.into())
                        && returns(
                            &settings.speech,
                            place.channel,
                            settings.is_enabled(Feature::Speech),
                            listeners(&guild, place.channel).len(),
                        ),
                )
            });
            let Some(wanted) = wanted else {
                continue;
            };
            if !wanted {
                if let Err(error) = app.store.forget_place(server.get(), account).await {
                    tracing::warn!(%server, %error, "cannot forget the voice channel");
                }
                break;
            }
            let channel = ChannelId::new(place.channel);
            match self.join(app, seat, channel, place.owner, place.text).await {
                Ok(_) => return,
                Err(error) => {
                    tracing::warn!(%server, account, %error, "cannot return to the voice channel yet");
                }
            }
        }
        self.leave_behind(seat).await;
    }

    /// Somebody came, went or moved. Without anybody left, she leaves after a
    /// while unless she is to stay.
    pub fn look_around(app: &Arc<App>, server: GuildId) {
        for (seat, _) in app.speech.seats(server) {
            let app = Arc::clone(app);
            tokio::spawn(async move { app.speech.look_at(&app, seat).await });
        }
    }

    async fn look_at(&self, app: &App, seat: Seat) {
        let Seat { server, account } = seat;
        let Some(main) = self.context(0) else {
            return;
        };
        let empty = |room: &Room| {
            main.cache
                .guild(server)
                .is_some_and(|guild| listeners(&guild, room.channel).is_empty())
        };
        let Some(room) = self.room(seat) else {
            return;
        };
        let since = {
            let now_empty = empty(&room);
            let mut rooms = lock(&self.rooms);
            let Some(room) = rooms.get_mut(&seat) else {
                return;
            };
            if !now_empty {
                room.deserted = None;
                return;
            }
            if room.deserted.is_some() {
                // Somebody else is waiting already.
                return;
            }
            *room.deserted.insert(Instant::now())
        };
        tokio::time::sleep(DESERTED).await;
        let moving = self.moving(seat).lock_owned().await;
        let Some(room) = self.room(seat) else {
            return;
        };
        if room.deserted != Some(since) || !empty(&room) {
            return;
        }
        let stays = app
            .server(server.get())
            .await
            .is_ok_and(|settings| settings.speech.stays(room.channel));
        if stays {
            // Looked at again when she no longer has to stay.
            if let Some(room) = lock(&self.rooms).get_mut(&seat) {
                room.deserted = None;
            }
            return;
        }
        self.leave(app, seat).await;
        drop(moving);
        tracing::info!(%server, account, "left an empty voice channel");
        let text = deserted(language(app, server).await, room.channel);
        self.tell(room.text, &text).await;
    }

    /// After a restart Discord may still show Himeko in a channel in which
    /// nothing is read any more.
    async fn leave_behind(&self, seat: Seat) {
        let Seat { server, account } = seat;
        let _moving = self.moving(seat).lock_owned().await;
        if self.room(seat).is_some() {
            return;
        }
        let Some(context) = self.context(account) else {
            return;
        };
        let Some(channel) = own_channel(&context, server) else {
            return;
        };
        let Some(songbird) = songbird::get(&context).await else {
            return;
        };
        // Discord ignores a request to leave from a session that is not the one
        // in the channel, so the place is taken over first.
        if let Err(error) = songbird.join(server, channel).await {
            tracing::warn!(%server, %error, "cannot take over an earlier voice session");
        }
        match songbird.remove(server).await {
            Ok(()) => tracing::info!(%server, "left a voice channel of an earlier run"),
            Err(error) => tracing::warn!(%server, %error, "cannot leave an earlier voice channel"),
        }
    }

    /// Somebody moved Himeko, or took it out of the channel.
    pub async fn moved(&self, app: &App, seat: Seat, channel: Option<ChannelId>) {
        let Seat { server, account } = seat;
        match channel {
            Some(channel) => {
                let (place, from) = {
                    let mut rooms = lock(&self.rooms);
                    let Some(room) = rooms.get_mut(&seat) else {
                        lock(&self.arriving).insert(seat, channel.get());
                        return;
                    };
                    if room.channel == channel.get() {
                        return;
                    }
                    let from = std::mem::replace(&mut room.channel, channel.get());
                    room.deserted = None;
                    let place = Place {
                        channel: room.channel,
                        owner: room.owner,
                        text: room.text,
                    };
                    (place, from)
                };
                if let Err(error) = app.store.keep_place(server.get(), account, place).await {
                    tracing::warn!(%server, %error, "cannot remember the voice channel");
                }
                let stays = app
                    .server(server.get())
                    .await
                    .is_ok_and(|settings| settings.speech.stay.contains(&from));
                if stays
                    && let Err(error) = app
                        .change_server(server.get(), move |settings| {
                            settings.speech.move_stay(from, place.channel);
                        })
                        .await
                {
                    tracing::warn!(%server, %error, "cannot keep her in the new voice channel");
                }
            }
            None => {
                // Joining elsewhere also passes through here: only a session
                // that is not being changed right now has really ended.
                let Ok(_moving) = self.moving(seat).try_lock_owned() else {
                    return;
                };
                if self.leave(app, seat).await {
                    tracing::info!(%server, account, "was taken out of the voice channel");
                }
            }
        }
    }

    pub fn is_silenced(&self, user: u64) -> Option<i64> {
        let record = *lock(&self.sanctions).get(&user)?;
        record
            .is_silenced(crate::app::now())
            .then_some(record.until)
    }

    pub fn pardon(&self, user: u64) {
        lock(&self.sanctions).remove(&user);
    }

    /// Takes back what somebody wrote, in every channel or in one server.
    pub fn silence(&self, server: Option<u64>, user: u64) -> usize {
        let rooms = self.rooms();
        rooms
            .iter()
            .filter(|(seat, _)| server.is_none_or(|server| server == seat.server.get()))
            .map(|(_, room)| room.session.silence(user))
            .sum()
    }

    pub fn prefixes(&self, server: u64) -> Vec<String> {
        lock(&self.prefixes)
            .get(&server)
            .map(|known| known.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn know_prefix(&self, server: u64, prefix: String) {
        lock(&self.prefixes)
            .entry(server)
            .or_default()
            .insert(prefix);
    }

    pub fn forget_prefix(&self, server: u64, prefix: &str) {
        if let Some(known) = lock(&self.prefixes).get_mut(&server) {
            known.remove(prefix);
        }
    }

    pub fn forget_prefixes(&self, server: u64) {
        lock(&self.prefixes).remove(&server);
    }

    /// Returns a prefix that became certain.
    pub fn learn(&self, server: u64, message: &Message) -> Option<String> {
        // Managers can still add more by hand.
        if self.prefixes(server).len() >= MOST_LEARNED {
            return None;
        }
        learn(&mut lock(&self.learner), server, message)
    }

    /// Languages, voices and requests for a text.
    pub async fn pieces(
        &self,
        app: &App,
        server: &ServerSettings,
        user: u64,
        text: String,
    ) -> Result<Vec<Piece>, himeko_store::Error> {
        let own = app.user(user).await?;
        let gender = own
            .gender
            .or(server.speech.gender)
            .unwrap_or(app.config.get().speech.default_gender);
        let (router, dictionary) = (Arc::clone(&self.router), app.dictionary.get());
        // Telling languages apart is pure work, a few milliseconds of it.
        let segments = tokio::task::spawn_blocking(move || router.route(&text, &dictionary))
            .await
            .unwrap_or_default();
        Ok(self.synthesizer.pieces(segments, gender, own.speed))
    }

    /// Checks the length of a text and prepares it.
    pub async fn prepare(
        &self,
        app: &App,
        server: &ServerSettings,
        user: u64,
        text: String,
    ) -> Result<Result<Vec<Piece>, Unheard>, himeko_store::Error> {
        let characters = text::graphemes(&text);
        let limit = match server.speech.max_chars {
            0 => SAFETY_LIMIT,
            limit => SAFETY_LIMIT.min(limit as usize),
        };
        if characters > limit {
            return Ok(Err(Unheard::TooLong { characters, limit }));
        }
        let pieces = self.pieces(app, server, user, text).await?;
        Ok(match pieces.len() {
            0 => Err(Unheard::Nothing),
            count if count > MOST_PIECES => Err(Unheard::TooMixed),
            _ => Ok(pieces),
        })
    }

    /// Says it in each of the rooms. Told as full only if it is said nowhere.
    pub async fn say(
        &self,
        app: &App,
        rooms: &[Room],
        request: Request_<'_>,
    ) -> Result<Result<(), Unheard>, himeko_store::Error> {
        let settings = app.server(request.server.get()).await?;
        let preview = crate::call::shorten(&request.text, 60);
        let pieces = match self
            .prepare(app, &settings, request.user, request.text)
            .await?
        {
            Ok(pieces) => pieces,
            Err(unheard) => return Ok(Err(unheard)),
        };
        let speech = &settings.speech;
        let name = if speech.attribution == Attribution::Disabled {
            None
        } else {
            let locale = settings.locale.unwrap_or_default();
            let name = filter::safe_name(request.name)
                .unwrap_or_else(|| locale.pick("ai đó", "somebody").to_owned());
            let sentence = format!("{name} {}", locale.pick("nói", "says"));
            self.pieces(app, &settings, request.user, sentence)
                .await?
                .into_iter()
                .reduce(|mut all, more| {
                    all.text = format!("{} {}", all.text, more.text);
                    all
                })
        };
        let said = Said {
            order: request.order,
            user: request.user,
            author: request.author,
            preview,
            pieces,
            name,
            written: request.written,
        };
        let mut heard = false;
        for room in rooms {
            room.session.attribute(speech.attribution, speech.silence);
            heard |= room.session.say(said.clone()).is_ok();
        }
        Ok(if heard { Ok(()) } else { Err(Unheard::Full) })
    }

    /// Reads a message aloud if everything speaks for it.
    pub async fn hear(
        &self,
        app: &App,
        context: &Context,
        message: &Message,
    ) -> Result<(), crate::call::Failure> {
        let written = Instant::now();
        let Some(server) = message.guild_id else {
            return Ok(());
        };
        let rooms = self.rooms_in(server);
        if rooms.is_empty() {
            return Ok(());
        }
        let skipped = |why: &str| {
            tracing::debug!(%server, message = message.id.get(), why, "a message is not read");
        };
        if message.author.bot || message.webhook_id.is_some() || message.content.starts_with('/') {
            return Ok(());
        }
        let settings = app.server(server.get()).await?;
        let actor = crate::gateway::author(context, message);
        let sits = context.cache.guild(server).and_then(|guild| {
            let state = guild.voice_states.get(&message.author.id)?;
            Some(state.channel_id?.get())
        });
        let rooms = audience(rooms, message.channel_id.get(), sits, |room| {
            is_read(context, &settings, room, server, message.channel_id)
        });
        let why = if !settings.is_enabled(Feature::Speech) {
            Some("speech is turned off")
        } else if !app.policy.get().check(&actor, &REQUEST).is_allowed() {
            Some("the author may not use speech")
        } else if self.is_silenced(actor.user).is_some() {
            Some("the author is silenced")
        } else if rooms.is_empty() {
            Some("this channel is not read")
        } else {
            None
        };
        if let Some(why) = why {
            skipped(why);
            return Ok(());
        }
        let user = actor.user;
        let locale = settings.locale.unwrap_or_default();
        let known = self.prefixes(server.get());
        let command = prefix::is_command(&message.content, known.iter().map(String::as_str))
            || prefix::is_common(&message.content);
        if command && !settings.speech.announce_commands {
            skipped("a command");
            return Ok(());
        }
        let text = if command {
            locale.pick("đã dùng một lệnh", "used a command").to_owned()
        } else {
            speakable(context, message)
        };
        if text.is_empty() {
            skipped("nothing to say");
            return Ok(());
        }
        let verdict = self.flood(server, user, &message.content, &text);
        if verdict != Verdict::Fine {
            skipped("too much at once");
        }
        match verdict {
            Verdict::Fine => {}
            Verdict::Warned | Verdict::TooLong => {
                let warning = warning(verdict, locale);
                tell(
                    context,
                    message.channel_id.get(),
                    &format!("<@{user}> {warning}"),
                )
                .await;
                return Ok(());
            }
            Verdict::Flooding => return self.punish(app, context, message, locale).await,
        }
        let name = message
            .member
            .as_ref()
            .and_then(|member| member.nick.as_deref())
            .unwrap_or_else(|| message.author.display_name());
        let request = Request_ {
            server,
            user,
            author: user,
            name,
            order: message.id.get(),
            text,
            written,
        };
        match self.say(app, &rooms, request).await? {
            Ok(()) | Err(Unheard::Nothing) => {}
            Err(Unheard::Full) => {
                tracing::info!(%server, "a message was dropped: the queue is full")
            }
            Err(too_long) => {
                tell(
                    context,
                    message.channel_id.get(),
                    &format!("<@{user}> {}", too_long.text(locale)),
                )
                .await;
            }
        }
        Ok(())
    }

    /// Notes what somebody wants read, and tells whether it is too much. What
    /// they write and what they ask for by command count together.
    pub fn flood(&self, server: GuildId, user: u64, raw: &str, spoken: &str) -> Verdict {
        let mut watches = lock(&self.watches);
        let now = crate::app::now();
        if watches.len() > 2000 {
            watches.retain(|_, watch| !watch.is_stale(now));
        }
        watches
            .entry((server.get(), user))
            .or_default()
            .hear(now, raw, spoken, &Limits::default())
    }

    /// Stops reading for somebody, unless they own the bot.
    pub async fn penalize(
        &self,
        app: &App,
        user: u64,
    ) -> Result<Option<Record>, himeko_store::Error> {
        if app.policy.get().is_owner(user) {
            return Ok(None);
        }
        let clean = i64::from(app.config.get().speech.clean_days) * 86_400;
        let record = app.store.offend(user, crate::app::now(), clean).await?;
        lock(&self.sanctions).insert(user, record);
        self.silence(None, user);
        Ok(Some(record))
    }

    async fn punish(
        &self,
        app: &App,
        context: &Context,
        message: &Message,
        locale: Locale,
    ) -> Result<(), crate::call::Failure> {
        let user = message.author.id.get();
        let Some(record) = self.penalize(app, user).await? else {
            return Ok(());
        };
        let text = locale.pick(
            "spam nên mình ngừng đọc tin của bạn; mình sẽ đọc lại",
            "was flooding, so I stopped reading their messages; I will start again",
        );
        tell(
            context,
            message.channel_id.get(),
            &format!("<@{user}> {text} <t:{}:R>.", record.until),
        )
        .await;
        Ok(())
    }
}

/// What whoever wants too much read is told the first time.
pub const fn warning(verdict: Verdict, locale: Locale) -> &'static str {
    if matches!(verdict, Verdict::TooLong) {
        locale.pick(
            "Bạn gửi nhiều chữ quá nên mình đọc không kịp, mình bỏ qua tin này. Đợi khoảng 20 giây rồi nhắn tiếp nhé.",
            "That is more text than I can read in time, so I skipped this message. Wait about 20 seconds.",
        )
    } else {
        locale.pick(
            "Bạn gửi quá nhanh hoặc lặp lại quá nhiều nên mình bỏ qua bớt. Tiếp tục thì mình sẽ tạm ngừng đọc cho bạn.",
            "You are sending too fast or repeating too much, so I am skipping some. If it goes on, I will stop reading yours for a while.",
        )
    }
}

/// In which of the rooms a message is read. The chat of a voice channel
/// belongs to that channel, and people are heard where they sit. What somebody
/// outside writes is for every room that reads the channel.
fn audience(
    mut rooms: Vec<Room>,
    channel: u64,
    sits: Option<u64>,
    is_read: impl Fn(&Room) -> bool,
) -> Vec<Room> {
    rooms.retain(is_read);
    for wanted in [Some(channel), sits].into_iter().flatten() {
        if let Some(at) = rooms.iter().position(|room| room.channel == wanted) {
            return vec![rooms.swap_remove(at)];
        }
    }
    rooms
}

/// The message as text, with names instead of mentions.
pub fn speakable(context: &Context, message: &Message) -> String {
    let users: Vec<(u64, String)> = message
        .mentions
        .iter()
        .filter_map(|user| {
            let nick = message.guild_id.and_then(|server| {
                context
                    .cache
                    .guild(server)?
                    .members
                    .get(&user.id)
                    .and_then(|member| member.nick.clone())
            });
            Some((
                user.id.get(),
                filter::safe_name(nick.as_deref().unwrap_or_else(|| user.display_name()))?,
            ))
        })
        .collect();
    let attachments: Vec<Attachment> = message
        .attachments
        .iter()
        .map(|file| Attachment::classify(file.content_type.as_deref(), &file.filename))
        .collect();
    filter::speakable(&Source {
        content: &message.content,
        users: &users,
        attachments: &attachments,
        stickers: message.sticker_items.len(),
    })
}

/// Whether the server wants messages of this channel to be read.
fn is_read(
    context: &Context,
    settings: &ServerSettings,
    room: &Room,
    server: GuildId,
    channel: ChannelId,
) -> bool {
    let excluded = |id: ChannelId| settings.speech.excluded_channels.contains(&id.get());
    if excluded(channel) {
        return false;
    }
    let Some(guild) = context.cache.guild(server) else {
        return channel.get() == room.channel && settings.speech.input != Input::Manual;
    };
    // A thread belongs to its channel.
    let parent = guild
        .threads
        .iter()
        .find(|thread| thread.id == channel)
        .and_then(|thread| thread.parent_id);
    if parent.is_some_and(excluded) {
        return false;
    }
    let own_chat = channel.get() == room.channel;
    let linked = [Some(channel), parent]
        .into_iter()
        .flatten()
        .any(|id| settings.speech.linked_channels.contains(&id.get()));
    match settings.speech.input {
        Input::Manual => false,
        Input::VoiceChat => own_chat,
        Input::Linked => linked,
        Input::Combined => {
            own_chat || linked || is_public_to_listeners(&guild, room, channel, parent)
        }
    }
}

/// Whether everybody who hears it could also read it. Private threads and
/// listeners whose roles are unknown count against it.
fn is_public_to_listeners(
    guild: &Guild,
    room: &Room,
    channel: ChannelId,
    parent: Option<ChannelId>,
) -> bool {
    let private = guild.threads.iter().any(|thread| {
        thread.id == channel && thread.kind == serenity::all::ChannelType::PrivateThread
    });
    let Some(channel) = guild.channels.get(&parent.unwrap_or(channel)) else {
        return false;
    };
    let everyone = |guild: &Guild| {
        guild
            .roles
            .get(&serenity::all::RoleId::new(guild.id.get()))
            .is_some_and(|role| {
                let general = role.permissions;
                let own = channel.permission_overwrites.iter().find(|overwrite| {
                    overwrite.kind == serenity::all::PermissionOverwriteType::Role(role.id)
                });
                own.map_or(general, |own| (general & !own.deny) | own.allow)
                    .view_channel()
            })
    };
    let listeners = listeners(guild, room.channel);
    !private
        // With nobody there it is not known who will hear it.
        && !listeners.is_empty()
        && listeners.into_iter().all(|user| {
            guild.members.get(&user).map_or_else(
                || everyone(guild),
                |member| guild.user_permissions_in(channel, member).view_channel(),
            )
        })
}

/// People in a voice channel, without bots as far as they are known.
pub fn listeners(guild: &Guild, channel: u64) -> Vec<UserId> {
    guild
        .voice_states
        .values()
        .filter(|state| state.channel_id.is_some_and(|id| id.get() == channel))
        .filter(|state| {
            let member = state
                .member
                .as_ref()
                .or_else(|| guild.members.get(&state.user_id));
            !member.is_some_and(|member| member.user.bot)
        })
        .map(|state| state.user_id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn she_returns_to_people_and_to_where_she_has_to_stay() {
        let speech = |rejoin, always| SpeechSettings {
            rejoin,
            always,
            ..SpeechSettings::default()
        };
        assert!(returns(&speech(true, false), 1, true, 1));
        assert!(
            !returns(&speech(true, false), 1, true, 0),
            "nobody is there"
        );
        assert!(!returns(&speech(false, false), 1, true, 1), "not wanted");
        assert!(returns(&speech(false, true), 1, true, 0), "all day long");
        assert!(!returns(&speech(true, true), 1, false, 5), "switched off");
    }

    /// Songbird reports every attempt to return that fails as a loss, too.
    #[tokio::test]
    async fn a_lost_connection_is_lost_once() {
        let config = crate::config::Config::parse("bot: {token: a.b.c, owner_id: 1}\n").unwrap();
        let app = App::new(
            Arc::new(crate::app::Snapshot::new(config)),
            "config.yml".into(),
            himeko_store::Store::in_memory().await.unwrap(),
        )
        .await
        .unwrap();
        let speech = &app.speech;
        let seat = Seat {
            server: GuildId::new(7),
            account: 0,
        };
        let room = crate::speech::silent_room(5);
        let session = Arc::clone(&room.session);
        lock(&speech.rooms).insert(seat, room);
        assert!(speech.set_lost(seat, &session, true));
        assert!(!speech.set_lost(seat, &session, true), "a failed attempt");
        assert!(speech.set_lost(seat, &session, false), "she is back");
        assert!(speech.set_lost(seat, &session, true), "lost again");
        let other = crate::speech::silent_room(5).session;
        assert!(!speech.set_lost(seat, &other, false), "an earlier session");
        assert!(speech.room(seat).unwrap().lost);
    }

    #[tokio::test]
    async fn she_is_nowhere_in_a_server_she_was_removed_from() {
        let config = crate::config::Config::parse("bot: {token: a.b.c, owner_id: 1}\n").unwrap();
        let app = App::new(
            Arc::new(crate::app::Snapshot::new(config)),
            "config.yml".into(),
            himeko_store::Store::in_memory().await.unwrap(),
        )
        .await
        .unwrap();
        let speech = &app.speech;
        let seat = |server, account| Seat {
            server: GuildId::new(server),
            account,
        };
        for seat in [seat(7, 0), seat(7, 1), seat(7, 2), seat(8, 0)] {
            lock(&speech.rooms).insert(seat, crate::speech::silent_room(5));
        }
        let left = || lock(&speech.rooms).keys().copied().collect::<Vec<_>>();
        speech.removed(&app, GuildId::new(7), 2).await;
        assert_eq!(left(), [seat(7, 0), seat(7, 1), seat(8, 0)], "a helper");
        speech.removed(&app, GuildId::new(7), 0).await;
        assert_eq!(left(), [seat(8, 0)], "the main account");
    }

    #[tokio::test]
    async fn who_asks_for_too_much_is_warned_and_then_silenced() {
        let config = crate::config::Config::parse("bot: {token: a.b.c, owner_id: 1}\n").unwrap();
        let app = App::new(
            Arc::new(crate::app::Snapshot::new(config)),
            "config.yml".into(),
            himeko_store::Store::in_memory().await.unwrap(),
        )
        .await
        .unwrap();
        let speech = &app.speech;
        let ask = |server| speech.flood(GuildId::new(server), 5, "mua đi", "mua đi");
        for _ in 0..Limits::default().repeats {
            assert_eq!(ask(7), Verdict::Fine);
        }
        assert_eq!(ask(8), Verdict::Fine, "another server");
        assert_eq!((ask(7), ask(7)), (Verdict::Warned, Verdict::Flooding));
        assert!(speech.penalize(&app, 5).await.unwrap().is_some());
        assert!(speech.is_silenced(5).is_some());
        assert!(speech.penalize(&app, 1).await.unwrap().is_none());
        assert!(speech.is_silenced(1).is_none(), "the owner of the bot");
    }

    #[test]
    fn an_account_is_chosen_for_a_channel() {
        let with = |channel| Standing::In {
            channel,
            movable: false,
        };
        let away = Standing::In {
            channel: 8,
            movable: true,
        };
        use Standing::{Coming, Free};
        let choose = |standings: &[Standing]| {
            let all: Vec<_> = (0..).zip(standings.iter().copied()).collect();
            super::choose(&all, 5)
        };
        assert_eq!(choose(&[Free, with(5)]), Choice::Here(1));
        assert_eq!(choose(&[with(6), Free, Free]), Choice::Free(1));
        // Nobody is called away while another account is free.
        assert_eq!(choose(&[away, Free]), Choice::Free(1));
        assert_eq!(choose(&[with(6), away]), Choice::Away(1));
        // Two people who ask at once get one account, not two.
        assert_eq!(choose(&[Coming(5), Free]), Choice::Wait);
        assert_eq!(choose(&[with(6), Coming(7)]), Choice::Wait);
        assert_eq!(choose(&[with(6), with(7)]), Choice::Busy(vec![6, 7]));
        assert_eq!(choose(&[]), Choice::Nobody);
    }

    #[tokio::test]
    async fn a_message_is_read_where_it_belongs() {
        let rooms: Vec<Room> = [5, 6, 7].map(crate::speech::silent_room).into();
        let heard = |channel, sits, read: &[u64]| {
            let found = audience(rooms.clone(), channel, sits, |room| {
                read.contains(&room.channel)
            });
            found.iter().map(|room| room.channel).collect::<Vec<_>>()
        };
        assert_eq!(heard(6, Some(5), &[5, 6, 7]), [6], "the chat of a channel");
        assert_eq!(heard(1, Some(7), &[5, 6, 7]), [7], "where they sit");
        assert_eq!(heard(1, None, &[5, 7]), [5, 7], "from outside");
        assert_eq!(
            heard(1, Some(6), &[5, 7]),
            [5, 7],
            "not read where they sit"
        );
        assert!(heard(1, Some(5), &[]).is_empty());
    }

    /// gTTS answers at 24 kHz. Without this feature Songbird refuses anything
    /// but 48 kHz, and only once it is connected to a voice channel.
    #[test]
    fn songbird_plays_the_sample_rates_of_the_providers() {
        let manifest = include_str!("../../Cargo.toml");
        let songbird = manifest.split("\nsongbird = ").nth(1).unwrap();
        assert!(songbird.split(']').next().unwrap().contains("\"resample\""));
    }
}
