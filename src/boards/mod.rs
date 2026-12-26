//! Messages with buttons that many people use: polls, votes, suggestions,
//! giveaways and matches.
//!
//! Each kind says what a click changes and how it looks. Clicks are decided one
//! after another inside the database, so two at once cannot both take the last
//! seat, and everything survives a restart.

pub mod community;
pub mod matches;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use himeko_core::policy::{Actor, Feature, Level, Request};
use himeko_core::settings::Locale;
use himeko_store::{Activity, Kind, NewActivity};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serenity::all::{
    ButtonStyle, ChannelId, Context, CreateActionRow, CreateButton, EditMessage, MessageId,
};

use crate::app::{App, now};
use crate::call::{Answer, Call, Failure, Reply};

/// Vietnamese and English.
pub type Said = (&'static str, &'static str);

pub struct Presser {
    pub user: u64,
    pub roles: BTreeSet<u64>,
    /// May direct what somebody else started.
    pub manager: bool,
    /// The bot's owner may do everything.
    pub owner: bool,
}

impl Presser {
    pub fn new(app: &App, actor: &Actor) -> Self {
        let owner = app.policy.get().is_owner(actor.user);
        Self {
            user: actor.user,
            roles: actor.roles.iter().copied().collect(),
            manager: actor.manages_server || owner,
            owner,
        }
    }
}

pub trait Board: Serialize + DeserializeOwned + Send + Sync + Sized + 'static {
    const KIND: Kind;
    const FEATURE: Feature;
    /// The command that makes them. Whoever may not use it may not press either.
    const COMMAND: &'static str = Self::KIND.name();

    /// What whoever just clicked is told alone, because the board does not show
    /// it.
    fn told(_: &Activity<Self>, _user: u64) -> Option<Said> {
        None
    }

    /// Who won something by chance.
    fn drawn(_: &Activity<Self>) -> Vec<u64> {
        Vec::new()
    }

    /// Draws others instead of those.
    fn replace(_: &mut Activity<Self>, _absent: &[u64]) {}

    /// Changes the board, or says why not.
    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        values: &[String],
    ) -> Result<(), Said>;

    /// Decides the result. May run again after a crash and has to keep what
    /// was decided before.
    fn finish(board: &mut Activity<Self>);

    fn render(board: &Activity<Self>, locale: Locale) -> Reply;

    /// A new message about the result.
    fn announce(_: &Activity<Self>, _: Locale) -> Option<Reply> {
        None
    }
}

pub const CLOSED: Said = ("Mục này đã kết thúc.", "This has ended.");
pub const NOT_YOURS: Said = (
    "Chỉ người tạo hoặc quản lý mới làm được.",
    "Only whoever started this or a manager can do that.",
);
const GONE: Said = ("Mục này không còn nữa.", "This no longer exists.");
const NOT_ELIGIBLE: Said = (
    "Bạn không thuộc nhóm được tham gia.",
    "You are not in the group that can take part.",
);

pub fn directs<T>(board: &Activity<T>, by: &Presser) -> bool {
    by.manager || board.creator == by.user
}

pub fn eligible(role: Option<u64>, by: &Presser) -> Result<(), Said> {
    if by.owner || role.is_none_or(|role| by.roles.contains(&role)) {
        Ok(())
    } else {
        Err(NOT_ELIGIBLE)
    }
}

fn is_over<T>(board: &Activity<T>, now: i64) -> bool {
    !board.open || board.closes.is_some_and(|closes| closes <= now)
}

/// `poll:12:3`
pub fn button(kind: Kind, id: u64, action: &str, label: &str, style: ButtonStyle) -> CreateButton {
    CreateButton::new(format!("{}:{id}:{action}", kind.name()))
        .label(crate::call::shorten(label, 80))
        .style(style)
}

pub fn rows(buttons: Vec<CreateButton>) -> Vec<CreateActionRow> {
    let mut buttons = buttons.into_iter().peekable();
    let mut rows = Vec::new();
    while buttons.peek().is_some() {
        rows.push(CreateActionRow::Buttons(buttons.by_ref().take(5).collect()));
    }
    rows
}

/// Puts a new board into the channel.
pub async fn start<B: Board>(
    call: &Call,
    channel: ChannelId,
    body: B,
    closes: Option<i64>,
) -> Result<(u64, MessageId), Failure> {
    let server = call.server()?.get();
    if call.app.store.open_activities(server, B::KIND).await? >= 50 {
        return Err(Failure::refuse(call.say(
            "Máy chủ đang có quá nhiều mục loại này chưa kết thúc.",
            "This server has too many of these open already.",
        )));
    }
    let new = NewActivity {
        kind: B::KIND,
        server,
        channel: channel.get(),
        creator: call.actor.user,
        closes,
        locale: call.locale,
    };
    let id = call.app.store.start_activity(new, &body).await?;
    let board = call
        .app
        .store
        .activity::<B>(B::KIND, id)
        .await?
        .ok_or_else(|| Failure::Internal("a new board is gone".into()))?;
    let locale = locale_of(&call.app, &board).await;
    match channel
        .send_message(
            &call.context.http,
            crate::gateway::message(B::render(&board, locale)),
        )
        .await
    {
        Ok(message) => {
            let message = message.id;
            change::<B, _>(&call.app, id, move |board| {
                board.message = Some(message.get());
                Ok(())
            })
            .await?
            .map_err(|(vi, en)| Failure::refuse(call.say(vi, en)))?;
            call.app.boards.notify_one();
            Ok((id, message))
        }
        Err(error) => {
            let _ = change::<B, _>(&call.app, id, |board| {
                board.open = false;
                Ok(())
            })
            .await?;
            Err(error.into())
        }
    }
}

/// The usual answer after starting one.
pub async fn started<B: Board>(call: &Call, body: B, closes: Option<i64>) -> Answer {
    let (id, _) = start(call, call.channel, body, closes).await?;
    Ok(Reply::text(format!(
        "{} **#{id}**",
        call.say("Đã tạo", "Created")
    )))
}

async fn change<B: Board, F>(
    app: &App,
    id: u64,
    act: F,
) -> Result<Result<Activity<B>, Said>, himeko_store::Error>
where
    F: FnOnce(&mut Activity<B>) -> Result<(), Said> + Send + 'static,
{
    let changed = app
        .store
        .change_activity::<B, (), Said>(B::KIND, id, act)
        .await;
    match changed {
        Ok(Some(Ok(((), board)))) => Ok(Ok(board)),
        Ok(Some(Err(why))) => Ok(Err(why)),
        Ok(None) => Ok(Err(GONE)),
        Err(error) => Err(error),
    }
}

/// A command changes a board that is shown elsewhere.
pub async fn direct<B: Board, F>(call: &Call, id: i64, act: F) -> Result<Activity<B>, Failure>
where
    F: FnOnce(&mut Activity<B>, &Presser) -> Result<(), Said> + Send + 'static,
{
    let (server, by) = (call.server()?.get(), Presser::new(&call.app, &call.actor));
    let id = u64::try_from(id).unwrap_or_default();
    let changed = change::<B, _>(&call.app, id, move |board| {
        // Another server's board does not exist here.
        if board.server != server {
            return Err(GONE);
        }
        act(board, &by)
    })
    .await?;
    let board = changed.map_err(|(vi, en)| Failure::refuse(call.say(vi, en)))?;
    show(&call.app, &call.context, &board).await;
    call.app.boards.notify_one();
    Ok(board)
}

/// Ends a board now. The result is shown as if its time had come.
pub async fn close<B: Board>(call: &Call, id: i64) -> Answer {
    let board = direct::<B, _>(call, id, |board, by| {
        if !directs(board, by) {
            return Err(NOT_YOURS);
        }
        if !board.open {
            return Err(CLOSED);
        }
        board.closes = Some(now());
        Ok(())
    })
    .await?;
    settle::<B>(&call.app, &call.context, board.id).await?;
    Ok(Reply::text(call.say("Đã kết thúc.", "Ended.")))
}

/// Everybody sees the same board: the server's language, or else the one that
/// whoever made it chose.
async fn locale_of<B>(app: &App, board: &Activity<B>) -> Locale {
    let shared = app.server(board.server).await.ok();
    if let Some(locale) = shared.and_then(|settings| settings.locale) {
        return locale;
    }
    if let Some(locale) = board.locale {
        return locale;
    }
    let creator = app.user(board.creator).await.ok();
    creator
        .and_then(|creator| creator.locale)
        .unwrap_or_default()
}

/// Brings the message up to date. Returns whether it is still there, as far as
/// one can tell.
async fn show<B: Board>(app: &App, context: &Context, board: &Activity<B>) -> bool {
    let Some(message) = board.message else {
        return true;
    };
    let reply = B::render(board, locale_of(app, board).await);
    let edit = EditMessage::new()
        .content(reply.content.clone())
        .allowed_mentions(reply.allowed())
        .embeds(reply.embeds)
        .components(reply.rows);
    if let Err(error) = ChannelId::new(board.channel)
        .edit_message(&context.http, MessageId::new(message), edit)
        .await
    {
        tracing::info!(id = board.id, %error, "cannot update a board; its message may be gone");
        return !is_missing(&error);
    }
    true
}

fn is_missing(error: &serenity::Error) -> bool {
    matches!(error, serenity::Error::Http(error)
        if error.status_code().is_some_and(|status| status.as_u16() == 404))
}

/// After drawing again: whoever left the server gives way to somebody else.
pub async fn only_present<B: Board>(
    call: &Call,
    board: Activity<B>,
) -> Result<Activity<B>, Failure> {
    let before = B::drawn(&board);
    let board = replace_absent(&call.app, &call.context, board).await?;
    if B::drawn(&board) != before {
        show(&call.app, &call.context, &board).await;
    }
    Ok(board)
}

/// Those who were drawn but left the server are replaced.
async fn replace_absent<B: Board>(
    app: &App,
    context: &Context,
    mut board: Activity<B>,
) -> Result<Activity<B>, himeko_store::Error> {
    let server = serenity::all::GuildId::new(board.server);
    let mut present = BTreeSet::new();
    for _ in 0..20 {
        let mut absent = Vec::new();
        for user in B::drawn(&board) {
            if present.contains(&user) {
                continue;
            }
            // Only a clear answer counts: a failure must not cost a prize.
            match context
                .http
                .get_member(server, serenity::all::UserId::new(user))
                .await
            {
                Err(error) if is_missing(&error) => absent.push(user),
                _ => {
                    present.insert(user);
                }
            }
        }
        if absent.is_empty() {
            break;
        }
        let changed = change::<B, _>(app, board.id, move |board| {
            B::replace(board, &absent);
            Ok(())
        })
        .await?;
        let Ok(changed) = changed else {
            break;
        };
        board = changed;
    }
    Ok(board)
}

/// First the result is stored, then it is told, and only then is the board
/// closed. A crash in between repeats the telling, never the decision.
async fn settle<B: Board>(
    app: &Arc<App>,
    context: &Context,
    id: u64,
) -> Result<(), himeko_store::Error> {
    // A command and the clock may both want to close it: one of them tells.
    let _alone = app.settling.lock().await;
    let decided = change::<B, _>(app, id, |board| {
        if !board.open {
            return Err(CLOSED);
        }
        B::finish(board);
        Ok(())
    })
    .await?;
    let Ok(board) = decided else {
        return Ok(());
    };
    let mut board = replace_absent(app, context, board).await?;
    board.open = false;
    // Whoever deleted the message did not want a result.
    let there = show(app, context, &board).await;
    if there
        && let Some(reply) = B::announce(&board, locale_of(app, &board).await)
        && let Err(error) = ChannelId::new(board.channel)
            .send_message(&context.http, crate::gateway::message(reply))
            .await
    {
        tracing::warn!(id, %error, "cannot announce a result");
    }
    let _ = change::<B, _>(app, id, |board| {
        board.open = false;
        Ok(())
    })
    .await?;
    // A click just before may still arrive and show it as open.
    app.clicks.pressed(id);
    let (app, context) = (Arc::clone(app), context.clone());
    tokio::spawn(async move {
        catch_up(&app, &context, &format!("{}:{id}", B::KIND.name())).await;
    });
    Ok(())
}

/// Closes what is due, for as long as the bot runs.
pub async fn watch(app: Arc<App>, context: Context) {
    loop {
        let wait = match close_due(&app, &context).await {
            Ok(wait) => wait,
            Err(error) => {
                tracing::error!(%error, "cannot close what is due");
                60
            }
        };
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(wait)) => {}
            () = app.boards.notified() => {}
        }
    }
}

async fn close_due(app: &Arc<App>, context: &Context) -> Result<u64, himeko_store::Error> {
    let mut soonest = 1;
    for (id, kind) in app.store.due_activities(now()).await? {
        let settled = match kind {
            Kind::Poll => settle::<community::Poll>(app, context, id).await,
            Kind::Vote => settle::<community::Vote>(app, context, id).await,
            Kind::Suggestion => settle::<community::Suggestion>(app, context, id).await,
            Kind::Giveaway => settle::<community::Giveaway>(app, context, id).await,
            Kind::Lobby => settle::<matches::Match>(app, context, id).await,
        };
        // One that cannot be closed must not hold up the others.
        if let Err(error) = settled {
            tracing::error!(id, %error, "cannot close a board");
            soonest = 60;
        }
    }
    let next = app
        .store
        .next_close()
        .await?
        .map_or(3600, |closes| closes - now());
    Ok(u64::try_from(next.clamp(soonest, 3600)).unwrap_or(60))
}

pub enum Pressed {
    /// Replaces the message that was clicked. The rest is for whoever clicked.
    Shows(Reply, Option<&'static str>),
    Refused(String),
    /// The second half of a double click.
    Same,
}

/// Clicks a short while ago.
#[derive(Default)]
pub struct Clicks {
    /// Who pressed what.
    last: Mutex<HashMap<(u64, String), Instant>>,
    /// The boards that were pressed, and how often.
    boards: Mutex<HashMap<u64, u32>>,
}

impl Clicks {
    /// Most buttons take back what they did before, so a double click would do
    /// nothing at all.
    fn is_double(&self, user: u64, button: &str, now: Instant) -> bool {
        const DOUBLE: Duration = Duration::from_millis(700);
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.retain(|_, at| now.duration_since(*at) < DOUBLE);
        let double = last.contains_key(&(user, button.to_owned()));
        if !double {
            last.insert((user, button.to_owned()), now);
        }
        double
    }

    fn pressed(&self, board: u64) -> u32 {
        let mut boards = self.boards.lock().unwrap_or_else(PoisonError::into_inner);
        let count = boards.entry(board).or_default();
        *count += 1;
        *count
    }

    /// How often a board was pressed, if nobody pressed it after `count`.
    fn is_last(&self, board: u64, count: u32) -> bool {
        let mut boards = self.boards.lock().unwrap_or_else(PoisonError::into_inner);
        let last = boards.get(&board) == Some(&count);
        if last {
            boards.remove(&board);
        }
        last
    }
}

/// Clicks at the same time all show what they saw, and Discord may take them in
/// any order. After the last one the board is shown once more as it is.
pub async fn catch_up(app: &App, context: &Context, custom_id: &str) {
    let mut parts = custom_id.split(':');
    let (Some(kind), Some(Ok(id))) = (parts.next(), parts.next().map(str::parse)) else {
        return;
    };
    let count = app.clicks.pressed(id);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    if app.clicks.is_last(id, count) && count > 1 {
        show_again(app, context, kind, id).await;
    }
}

async fn show_again(app: &App, context: &Context, kind: &str, id: u64) {
    async fn again<B: Board>(app: &App, context: &Context, id: u64) {
        match app.store.activity::<B>(B::KIND, id).await {
            Ok(Some(board)) => {
                show(app, context, &board).await;
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(id, %error, "cannot read a board again"),
        }
    }
    macro_rules! dispatch {
        ($($board:ty),+) => {
            $(if kind == <$board as Board>::KIND.name() {
                return again::<$board>(app, context, id).await;
            })+
        };
    }
    dispatch!(
        community::Poll,
        community::Vote,
        community::Suggestion,
        community::Giveaway,
        matches::Match
    );
}

/// A click on a board. `None` if the button belongs to something else.
pub async fn press(
    app: &App,
    actor: &Actor,
    locale: Locale,
    custom_id: &str,
    values: Vec<String>,
) -> Result<Option<Pressed>, Failure> {
    let mut parts = custom_id.splitn(3, ':');
    let (kind, id, action) = (
        parts.next().unwrap_or_default(),
        parts.next().and_then(|id| id.parse().ok()),
        parts.next().unwrap_or_default(),
    );
    let Some(id) = id else {
        return Ok(None);
    };
    if values.is_empty() && app.clicks.is_double(actor.user, custom_id, Instant::now()) {
        return Ok(Some(Pressed::Same));
    }
    macro_rules! dispatch {
        ($($board:ty),+) => {
            $(if kind == <$board as Board>::KIND.name() {
                return pressed::<$board>(app, actor, locale, id, action, values).await.map(Some);
            })+
        };
    }
    dispatch!(
        community::Poll,
        community::Vote,
        community::Suggestion,
        community::Giveaway,
        matches::Match
    );
    Ok(None)
}

async fn pressed<B: Board>(
    app: &App,
    actor: &Actor,
    locale: Locale,
    id: u64,
    action: &str,
    values: Vec<String>,
) -> Result<Pressed, Failure> {
    let request = Request {
        feature: B::FEATURE,
        command: B::COMMAND,
        level: Level::Everyone,
    };
    let decision = app.policy.get().check(actor, &request);
    if !decision.is_allowed() {
        return Ok(Pressed::Refused(crate::registry::refusal(
            &decision,
            locale,
            app.config.get().bot.owner_id,
        )));
    }
    if let Some(server) = actor.server
        && !app.server(server).await?.is_enabled(B::FEATURE)
    {
        return Ok(Pressed::Refused(
            crate::registry::switched_off(locale).to_owned(),
        ));
    }
    let (server, by, action) = (actor.server, Presser::new(app, actor), action.to_owned());
    let changed = change::<B, _>(app, id, move |board| {
        if server != Some(board.server) {
            return Err(GONE);
        }
        if is_over(board, now()) {
            return Err(CLOSED);
        }
        B::press(board, &by, &action, &values)
    })
    .await?;
    match changed {
        Ok(board) => {
            app.boards.notify_one();
            let told = B::told(&board, actor.user).map(|(vi, en)| locale.pick(vi, en));
            let shown = B::render(&board, locale_of(app, &board).await);
            Ok(Pressed::Shows(shown, told))
        }
        Err((vi, en)) => Ok(Pressed::Refused(locale.pick(vi, en).to_owned())),
    }
}

/// `90`, `30m`, `2h`, `1h30`, `1 giờ`, `1d12h`: seconds. A bare number is
/// minutes.
pub fn duration(text: &str) -> Option<i64> {
    let text = himeko_core::search::fold(text.trim());
    if let Ok(minutes) = text.parse::<u32>() {
        return Some(i64::from(minutes) * 60);
    }
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (mut total, mut rest, mut before) = (0_i64, text.as_str(), 0);
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit());
        let (number, after) = rest.split_at(digits.unwrap_or(rest.len()));
        let word = after
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(after.len());
        let (word, after) = after.split_at(word);
        let unit = match word {
            // `1h30`
            "" if before == 3600 && number.len() == 2 => 60,
            "s" | "sec" | "second" | "seconds" | "giay" => 1,
            "m" | "p" | "min" | "mins" | "minute" | "minutes" | "phut" => 60,
            "h" | "g" | "hour" | "hours" | "gio" | "tieng" => 3600,
            "d" | "n" | "day" | "days" | "ngay" => 86_400,
            "w" | "t" | "week" | "weeks" | "tuan" => 604_800,
            _ => return None,
        };
        total = total.checked_add(number.parse::<i64>().ok()?.checked_mul(unit)?)?;
        (rest, before) = (after, unit);
    }
    (total > 0).then_some(total)
}

/// When something ends that was given a duration.
pub fn ends(call: &Call, name: &str, default: i64) -> Result<i64, Failure> {
    let seconds = match call.text(name) {
        Some(text) => duration(text),
        None => Some(default),
    };
    seconds
        .filter(|seconds| (30..=60 * 86_400).contains(seconds))
        .map(|seconds| now() + seconds)
        .ok_or_else(|| {
            Failure::refuse(call.say(
                "Thời lượng viết như `30 phút`, `2 giờ` hoặc `1 ngày 12 giờ`; từ 30 giây tới 60 ngày.",
                "Write a duration such as `30 minutes`, `2 hours` or `1 day 12 hours`, between 30 seconds and 60 days.",
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_read() {
        for (text, seconds) in [
            ("90", 5400),
            ("30m", 1800),
            ("2h", 7200),
            ("1d12h", 129_600),
            ("1 D", 86_400),
            ("45s", 45),
            ("1h30", 5400),
            ("1 giờ", 3600),
            ("30 phút", 1800),
            ("2 ngày 3 tiếng", 183_600),
            ("1 week", 604_800),
        ] {
            assert_eq!(duration(text), Some(seconds), "{text}");
        }
        for wrong in [
            "",
            "h",
            "2x",
            "1h5",
            "0",
            "0m",
            "-5m",
            "99999999999999999999h",
            "9223372036854775807w",
        ] {
            assert!(
                duration(wrong).is_none_or(|seconds| seconds == 0),
                "{wrong}"
            );
        }
    }

    pub fn board<B: Board>(body: B) -> Activity<B> {
        Activity {
            id: 1,
            kind: B::KIND,
            server: 9,
            channel: 5,
            message: Some(6),
            creator: 100,
            body,
            open: true,
            closes: None,
            locale: None,
            choices: Default::default(),
        }
    }

    pub fn person(user: u64) -> Presser {
        Presser {
            user,
            roles: BTreeSet::new(),
            manager: false,
            owner: false,
        }
    }

    #[test]
    fn a_double_click_counts_once_and_the_last_click_is_known() {
        let (clicks, start) = (Clicks::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!clicks.is_double(1, "poll:1:0", at(0)));
        assert!(clicks.is_double(1, "poll:1:0", at(200)));
        assert!(!clicks.is_double(1, "poll:1:1", at(200)));
        assert!(!clicks.is_double(2, "poll:1:0", at(200)));
        assert!(!clicks.is_double(1, "poll:1:0", at(1000)), "meant so");
        let (first, second) = (clicks.pressed(1), clicks.pressed(1));
        assert!(!clicks.is_last(1, first) && clicks.is_last(1, second));
        assert_eq!(clicks.pressed(1), 1);
    }
}
