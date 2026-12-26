//! Matches among friends: who plays, in which team, on which map.
//!
//! This organizes people on Discord. It does not talk to any game.

use std::collections::BTreeSet;

use himeko_core::maps::{self, Action, Series, Veto};
use himeko_core::policy::Feature;
use himeko_core::settings::Locale;
use himeko_core::teams::{self, Impossible, Wishes};
use himeko_store::{Activity, Kind};
use serde::{Deserialize, Serialize};
use serenity::all::{
    ButtonStyle, CreateActionRow, CreateEmbed, CreateEmbedFooter, CreateSelectMenu,
    CreateSelectMenuKind, CreateSelectMenuOption,
};

use super::community::people;
use super::{Board, CLOSED, NOT_YOURS, Presser, Said, button, directs, rows};
use crate::call::Reply;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Match {
    pub game: String,
    pub mode: String,
    /// In the order they joined.
    pub players: Vec<u64>,
    pub spectators: Vec<u64>,
    pub ready: BTreeSet<u64>,
    /// Seats of each team.
    pub sizes: Vec<usize>,
    /// Whether the sizes follow the number of players, up to this many.
    pub even_up_to: Option<usize>,
    pub names: Vec<String>,
    pub teams: Vec<Vec<u64>>,
    pub reserve: Vec<u64>,
    /// Players who stay in their team when it is shuffled.
    pub locked: BTreeSet<u64>,
    pub captains: Vec<Option<u64>>,
    pub apart: Vec<(u64, u64)>,
    pub pool: Vec<String>,
    pub excluded: Vec<String>,
    pub series: Series,
    pub maps: Vec<String>,
    pub veto: Option<Veto>,
    pub last: bool,
}

const FULL: Said = ("Đã đủ 100 người.", "There are 100 people already.");
const NOT_IN: Said = (
    "Người đó không có trong trận.",
    "That person is not in this match.",
);
const NO_TEAMS: Said = ("Chưa chia đội.", "There are no teams yet.");
const NO_TEAM: Said = ("Không có đội đó.", "There is no such team.");
const NO_MAPS: Said = (
    "Game này chưa có đủ map cho số ván đã chọn. Thêm map bằng `/maps set`.",
    "This game does not have enough maps for so many rounds. Add some with `/maps set`.",
);
const CHOOSING: Said = (
    "Đang cấm chọn map, hãy chọn xong đã nhé.",
    "The teams are still choosing maps; finish that first.",
);

const fn why(error: &Impossible) -> Said {
    match error {
        Impossible::TooFewTeams => (
            "Cần ít nhất hai đội, mỗi đội một người trở lên.",
            "At least two teams of one player are needed.",
        ),
        Impossible::TooManyPlayers => FULL,
        Impossible::TooFewPlayers => (
            "Số người ít hơn số đội.",
            "There are fewer players than teams.",
        ),
        Impossible::UnknownPlayer(_) => NOT_IN,
        Impossible::UnknownTeam(_) => NO_TEAM,
        Impossible::LockedTwice(_) => (
            "Có người bị khóa vào hai đội.",
            "Somebody is locked into two teams.",
        ),
        Impossible::TeamFull(_) => (
            "Số người bị khóa vượt quá chỗ của đội.",
            "More people are locked into a team than it has seats.",
        ),
        Impossible::LockedTogether(..) => (
            "Hai người cần tách nhau lại bị khóa chung đội.",
            "Two people who should be apart are locked into one team.",
        ),
        Impossible::Contradiction => (
            "Không có cách chia nào thỏa mọi yêu cầu.",
            "No division fulfils every wish.",
        ),
        Impossible::TooHard => (
            "Yêu cầu phức tạp quá, mình chưa tìm được cách chia.",
            "The wishes are too complex; I found no division.",
        ),
    }
}

impl Match {
    /// `attackers`, `defenders` and so on, else `Team 1`.
    fn team_name(&self, team: usize, locale: Locale) -> String {
        self.names
            .get(team)
            .cloned()
            .unwrap_or_else(|| format!("{} {}", locale.pick("Đội", "Team"), team + 1))
    }

    fn team_of(&self, player: u64) -> Option<usize> {
        self.teams.iter().position(|team| team.contains(&player))
    }

    /// Whether the teams are still choosing maps.
    fn is_choosing(&self) -> bool {
        self.veto.as_ref().is_some_and(|veto| veto.turn().is_some())
    }

    fn sizes_now(&self) -> Vec<usize> {
        match self.even_up_to {
            Some(most) => teams::even_sizes(self.players.len().min(most), self.sizes.len()),
            None => self.sizes.clone(),
        }
    }

    pub fn shuffle(&mut self) -> Result<(), Said> {
        let locked = self
            .locked
            .iter()
            .filter_map(|player| Some((*player, self.team_of(*player)?)))
            .collect();
        let wishes = Wishes {
            sizes: self.sizes_now(),
            locked,
            apart: self.apart.clone(),
        };
        let division =
            teams::divide(&mut rand::rng(), &self.players, &wishes).map_err(|error| why(&error))?;
        self.teams = division.teams;
        self.reserve = division.reserve;
        // A captain who changed sides leads the new team if nobody else does.
        let leaders: Vec<u64> = self.captains.iter().copied().flatten().collect();
        self.captains.fill(None);
        for leader in leaders {
            if let Some(team) = self.team_of(leader)
                && let Some(captain) = self.captains.get_mut(team)
                && captain.is_none()
            {
                *captain = Some(leader);
            }
        }
        // Other teams would not have banned and picked the same.
        if self.veto.is_some() {
            self.start_veto()?;
        }
        Ok(())
    }

    pub fn draw_maps(&mut self) -> Result<(), Said> {
        self.maps = maps::random(&mut rand::rng(), &self.pool, &self.excluded, self.series)
            .map_err(|_| NO_MAPS)?;
        self.veto = None;
        Ok(())
    }

    pub fn start_veto(&mut self) -> Result<(), Said> {
        if self.teams.len() != 2 {
            return Err((
                "Cấm chọn map cần đúng hai đội đã chia.",
                "Bans and picks need exactly two teams.",
            ));
        }
        let pool: Vec<String> = self
            .pool
            .iter()
            .filter(|map| !self.excluded.iter().any(|no| no.eq_ignore_ascii_case(map)))
            .cloned()
            .collect();
        if pool.len() > 25 {
            return Err((
                "Tối đa 25 map cho cấm chọn.",
                "Bans and picks take at most 25 maps.",
            ));
        }
        self.veto = Some(Veto::new(&pool, self.series).map_err(|_| NO_MAPS)?);
        self.maps.clear();
        self.follow_veto();
        Ok(())
    }

    fn follow_veto(&mut self) {
        if let Some(result) = self.veto.as_ref().and_then(Veto::result) {
            self.maps = result.into_iter().map(str::to_owned).collect();
        }
    }

    /// Everything about one person goes, except that the teams keep their rest.
    pub fn remove(&mut self, player: u64) {
        self.players.retain(|other| *other != player);
        self.spectators.retain(|other| *other != player);
        self.reserve.retain(|other| *other != player);
        self.ready.remove(&player);
        self.locked.remove(&player);
        self.apart.retain(|(a, b)| *a != player && *b != player);
        for team in &mut self.teams {
            team.retain(|other| *other != player);
        }
        for captain in &mut self.captains {
            if *captain == Some(player) {
                *captain = None;
            }
        }
    }

    /// After teams were made, latecomers wait on the reserve list.
    pub fn add(&mut self, player: u64) -> Result<(), Said> {
        if self.players.contains(&player) {
            return Ok(());
        }
        if self.players.len() >= teams::MAX_PLAYERS {
            return Err(FULL);
        }
        self.spectators.retain(|other| *other != player);
        self.players.push(player);
        if !self.teams.is_empty() {
            self.reserve.push(player);
        }
        Ok(())
    }

    /// Puts a player into a team, trading places if it is full.
    pub fn assign(&mut self, player: u64, team: usize) -> Result<(), Said> {
        if self.teams.is_empty() {
            return Err(NO_TEAMS);
        }
        if team >= self.teams.len() {
            return Err(NO_TEAM);
        }
        if !self.players.contains(&player) {
            return Err(NOT_IN);
        }
        let from = self.team_of(player);
        if from == Some(team) {
            return Ok(());
        }
        let parted = |a: u64, b: u64| {
            self.apart
                .iter()
                .any(|pair| *pair == (a, b) || *pair == (b, a))
        };
        let seats = self.sizes_now().get(team).copied().unwrap_or(0);
        let leaves = if self.teams[team].len() >= seats {
            let free = |other: &u64| !self.locked.contains(other);
            Some(self.teams[team].iter().copied().rev().find(free).ok_or((
                "Mọi người trong đội đó đều bị khóa.",
                "Everybody in that team is locked.",
            ))?)
        } else {
            None
        };
        let clash = self.teams[team]
            .iter()
            .any(|other| Some(*other) != leaves && parted(player, *other))
            || leaves.zip(from).is_some_and(|(leaver, from)| {
                self.teams[from]
                    .iter()
                    .any(|other| *other != player && parted(leaver, *other))
            });
        if clash {
            return Err((
                "Như vậy hai người cần tách nhau sẽ chung đội.",
                "That would put two people together who should be apart.",
            ));
        }
        match from {
            Some(from) => self.teams[from].retain(|other| *other != player),
            None => self.reserve.retain(|other| *other != player),
        }
        if let Some(leaver) = leaves {
            self.teams[team].retain(|other| *other != leaver);
            match from {
                Some(from) => self.teams[from].push(leaver),
                None => self.reserve.push(leaver),
            }
        }
        self.teams[team].push(player);
        for (team, captain) in self.captains.iter_mut().enumerate() {
            if captain.is_some_and(|captain| !self.teams[team].contains(&captain)) {
                *captain = None;
            }
        }
        Ok(())
    }

    pub fn appoint(&mut self, player: u64) -> Result<(), Said> {
        let team = self.team_of(player).ok_or(NOT_IN)?;
        self.captains[team] = Some(player);
        Ok(())
    }
}

impl Board for Match {
    const KIND: Kind = Kind::Lobby;
    const FEATURE: Feature = Feature::Gaming;
    const COMMAND: &'static str = "match";

    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        values: &[String],
    ) -> Result<(), Said> {
        let host = directs(board, by);
        let body = &mut board.body;
        if body.last {
            return Err(CLOSED);
        }
        match action {
            "join" => return body.add(by.user),
            "leave" => {
                body.remove(by.user);
                return Ok(());
            }
            "watch" => {
                body.remove(by.user);
                if body.spectators.len() >= teams::MAX_PLAYERS {
                    return Err(FULL);
                }
                body.spectators.push(by.user);
                return Ok(());
            }
            "ready" => {
                if !body.players.contains(&by.user) {
                    return Err(("Bạn cần tham gia trước.", "Please join first."));
                }
                if !body.ready.remove(&by.user) {
                    body.ready.insert(by.user);
                }
                return Ok(());
            }
            "map" => {
                let veto = body.veto.as_mut().ok_or(NO_MAPS)?;
                let (team, _) = veto.turn().ok_or(CLOSED)?;
                // The team's captain decides. Without one, the host does.
                let may = match body.captains.get(team).copied().flatten() {
                    Some(captain) => captain == by.user || by.manager,
                    None => host,
                };
                if !may {
                    return Err((
                        "Chỉ đội trưởng 👑 của đội đang tới lượt được chọn; đội chưa có đội trưởng thì người tạo trận chọn. Đặt đội trưởng: `/match player`.",
                        "Only the captain 👑 of the team whose turn it is chooses; without one, the match's creator does. Set a captain: `/match player`.",
                    ));
                }
                veto.act(team, values.first().ok_or(NO_MAPS)?)
                    .map_err(|_| ("Map đó không còn.", "That map is not left."))?;
                body.follow_veto();
                return Ok(());
            }
            _ => {}
        }
        if !host {
            return Err(NOT_YOURS);
        }
        match action {
            "shuffle" => body.shuffle(),
            "swap" => {
                if body.teams.is_empty() {
                    return Err(NO_TEAMS);
                }
                if body.is_choosing() {
                    return Err(CHOOSING);
                }
                if let Some(veto) = &mut body.veto {
                    for (team, ..) in &mut veto.done {
                        *team = 1 - (*team).min(1);
                    }
                }
                body.teams.rotate_left(1);
                body.captains.rotate_left(1);
                Ok(())
            }
            "maps" => body.draw_maps(),
            "veto" => body.start_veto(),
            "final" => {
                if body.teams.is_empty() {
                    return Err(NO_TEAMS);
                }
                if body.is_choosing() {
                    return Err(CHOOSING);
                }
                body.last = true;
                board.closes = Some(crate::app::now());
                Ok(())
            }
            _ => Err(CLOSED),
        }
    }

    fn finish(board: &mut Activity<Self>) {
        board.body.last = true;
    }

    fn render(board: &Activity<Self>, locale: Locale) -> Reply {
        let body = &board.body;
        let title = if body.mode.is_empty() {
            body.game.clone()
        } else {
            format!("{} · {}", body.game, body.mode)
        };
        let mark = |user: &u64| {
            let captain = if body.captains.contains(&Some(*user)) {
                " 👑"
            } else {
                ""
            };
            let ready = if body.ready.contains(user) {
                " ✅"
            } else {
                ""
            };
            let locked = if body.locked.contains(user) && !body.last {
                " 🔒"
            } else {
                ""
            };
            format!("<@{user}>{captain}{ready}{locked}")
        };
        let list = |users: &[u64]| {
            if users.is_empty() {
                "—".to_owned()
            } else {
                crate::call::shorten(&users.iter().map(mark).collect::<Vec<_>>().join("\n"), 1024)
            }
        };
        let mut embed = CreateEmbed::new().title(crate::call::shorten(&format!("🎮 {title}"), 256));
        let mut text = Vec::new();
        if !body.maps.is_empty() {
            text.push(format!("🗺️ **{}**", body.maps.join("** → **")));
        }
        if let Some(veto) = &body.veto {
            for (team, action, map) in &veto.done {
                let action = match action {
                    Action::Ban => locale.pick("cấm", "bans"),
                    Action::Pick => locale.pick("chọn", "picks"),
                };
                text.push(format!("{} {action} {map}", body.team_name(*team, locale)));
            }
            if let Some((team, action)) = veto.turn() {
                let action = match action {
                    Action::Ban => locale.pick("cấm một map", "ban a map"),
                    Action::Pick => locale.pick("chọn một map", "pick a map"),
                };
                let who = body
                    .captains
                    .get(team)
                    .copied()
                    .flatten()
                    .unwrap_or(board.creator);
                text.push(format!(
                    "➡️ **{}**: {action} ({} <@{who}>)",
                    body.team_name(team, locale),
                    locale.pick("người chọn:", "chosen by")
                ));
            }
        }
        if !body.last && !body.reserve.is_empty() {
            text.push(
                locale
                    .pick(
                        "-# Người vào sau ở Dự bị cho tới khi người tạo trận bấm **Chia đội**.",
                        "-# Whoever joins later is in reserve until the creator presses **Shuffle teams**.",
                    )
                    .to_owned(),
            );
        }
        if body.last {
            text.push(format!("**{}**", locale.pick("Đã chốt", "Final")));
        }
        embed = embed.description(crate::call::shorten(&text.join("\n"), 4000));
        if body.teams.is_empty() {
            embed = embed.field(
                format!(
                    "{} ({})",
                    locale.pick("Người chơi", "Players"),
                    body.players.len()
                ),
                list(&body.players),
                false,
            );
        }
        for (team, players) in body.teams.iter().enumerate() {
            embed = embed.field(
                crate::call::shorten(
                    &format!("{} ({})", body.team_name(team, locale), players.len()),
                    256,
                ),
                list(players),
                true,
            );
        }
        if !body.reserve.is_empty() {
            embed = embed.field(
                format!(
                    "{} ({})",
                    locale.pick("Dự bị", "Reserve"),
                    body.reserve.len()
                ),
                crate::call::shorten(&people(&body.reserve), 1024),
                false,
            );
        }
        if !body.spectators.is_empty() {
            embed = embed.field(
                locale.pick("Khán giả", "Spectators"),
                crate::call::shorten(&people(&body.spectators), 1024),
                false,
            );
        }
        let ready = format!(
            "#{} · {} {}/{}",
            board.id,
            locale.pick("Sẵn sàng", "Ready"),
            body.ready.len(),
            body.players.len()
        );
        let mut reply = Reply::embed(embed.footer(CreateEmbedFooter::new(ready)));
        if !board.open || body.last {
            return reply;
        }
        let make = |action: &str, vi: &str, en: &str, style| {
            button(Self::KIND, board.id, action, locale.pick(vi, en), style)
        };
        reply.rows = rows(vec![
            make("join", "Tham gia", "Join", ButtonStyle::Success),
            make("leave", "Rời", "Leave", ButtonStyle::Secondary),
            make("watch", "Làm khán giả", "Watch", ButtonStyle::Secondary),
            make("ready", "Sẵn sàng", "Ready", ButtonStyle::Success),
            make("shuffle", "Chia đội", "Shuffle teams", ButtonStyle::Primary),
            make("swap", "Đổi bên", "Swap sides", ButtonStyle::Secondary),
            make("maps", "Quay map", "Random map", ButtonStyle::Secondary),
            make(
                "veto",
                "Cấm chọn map",
                "Ban and pick",
                ButtonStyle::Secondary,
            ),
            make("final", "Chốt", "Finalize", ButtonStyle::Danger),
        ]);
        if let Some(veto) = body.veto.as_ref().filter(|veto| veto.turn().is_some()) {
            let options = veto
                .left()
                .iter()
                .map(|map| CreateSelectMenuOption::new(map, map))
                .collect();
            let menu = CreateSelectMenu::new(
                format!("{}:{}:map", Self::KIND.name(), board.id),
                CreateSelectMenuKind::String { options },
            );
            reply.rows.push(CreateActionRow::SelectMenu(
                menu.placeholder(locale.pick("Chọn map", "Choose a map")),
            ));
        }
        reply
    }
}

/// Everybody a text mentions, once.
pub fn mentioned(text: &str) -> Vec<u64> {
    let mut found = Vec::new();
    for part in text.split("<@").skip(1) {
        let digits: String = part
            .trim_start_matches('!')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(user) = digits.parse()
            && user != 0
            && part.trim_start_matches('!')[digits.len()..].starts_with('>')
            && !found.contains(&user)
        {
            found.push(user);
        }
    }
    found
}

/// What is neither a mention nor a word between two of them.
pub fn unknown_names(text: &str) -> Vec<String> {
    let mut rest = String::new();
    let mut parts = text.split('<');
    rest.push_str(parts.next().unwrap_or_default());
    for part in parts {
        match part.split_once('>') {
            Some((mention, after)) if !mentioned(&format!("<{mention}>")).is_empty() => {
                rest.push(',');
                rest.push_str(after);
            }
            _ => rest.push_str(part),
        }
    }
    rest.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|name| name.chars().any(char::is_alphanumeric))
        .filter(|name| !["và", "and", "với"].contains(&name.to_lowercase().as_str()))
        .map(str::to_owned)
        .collect()
}

/// Chooses the first maps of a new match at random, if there are enough.
pub fn first_maps(body: &mut Match) {
    // A game without maps is fine.
    let _ = body.draw_maps();
}

#[cfg(test)]
mod tests {
    use super::super::tests::{board, person};
    use super::*;

    fn game(players: u64, most: usize) -> Activity<Match> {
        board(Match {
            game: "VALORANT".into(),
            mode: String::new(),
            players: (1..=players).collect(),
            spectators: Vec::new(),
            ready: BTreeSet::new(),
            sizes: vec![5, 5],
            even_up_to: Some(most),
            names: Vec::new(),
            teams: Vec::new(),
            reserve: Vec::new(),
            locked: BTreeSet::new(),
            captains: vec![None, None],
            apart: Vec::new(),
            pool: ["A", "B", "C", "D", "E"].map(str::to_owned).into(),
            excluded: Vec::new(),
            series: Series::Bo1,
            maps: Vec::new(),
            veto: None,
            last: false,
        })
    }

    fn press(game: &mut Activity<Match>, user: u64, action: &str) -> Result<(), Said> {
        Match::press(game, &person(user), action, &[])
    }

    /// Nobody is lost and nobody is in two places.
    fn everybody(body: &Match) -> Vec<u64> {
        let mut all: Vec<u64> = body
            .teams
            .iter()
            .flatten()
            .chain(&body.reserve)
            .copied()
            .collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn too_many_players_wait_visibly() {
        let mut game = game(13, 10);
        press(&mut game, 100, "shuffle").unwrap();
        assert_eq!(
            (
                game.body.teams[0].len(),
                game.body.teams[1].len(),
                game.body.reserve.len()
            ),
            (5, 5, 3)
        );
        assert_eq!(everybody(&game.body), (1..=13).collect::<Vec<_>>());
        press(&mut game, 50, "join").unwrap();
        assert!(game.body.reserve.contains(&50));
    }

    #[test]
    fn only_the_host_directs() {
        let mut game = game(4, 10);
        for action in ["shuffle", "swap", "maps", "veto", "final"] {
            assert_eq!(press(&mut game, 1, action), Err(NOT_YOURS), "{action}");
        }
        assert_eq!(press(&mut game, 100, "swap"), Err(NO_TEAMS));
        press(&mut game, 100, "shuffle").unwrap();
        press(&mut game, 100, "final").unwrap();
        assert!(game.closes.is_some() && press(&mut game, 9, "join") == Err(CLOSED));
    }

    #[test]
    fn locked_players_and_separations_survive_shuffles() {
        let mut game = game(10, 10);
        game.body.apart = vec![(1, 2)];
        press(&mut game, 100, "shuffle").unwrap();
        let team = game.body.team_of(3);
        game.body.locked.insert(3);
        for _ in 0..30 {
            press(&mut game, 100, "shuffle").unwrap();
            assert_eq!(game.body.team_of(3), team);
            assert_ne!(game.body.team_of(1), game.body.team_of(2));
        }
    }

    #[test]
    fn moving_somebody_trades_places() {
        let mut game = game(11, 10);
        press(&mut game, 100, "shuffle").unwrap();
        let (waiting, target) = (game.body.reserve[0], 1);
        game.body.assign(waiting, target).unwrap();
        assert_eq!(game.body.team_of(waiting), Some(target));
        assert_eq!((game.body.teams[1].len(), game.body.reserve.len()), (5, 1));
        assert_eq!(everybody(&game.body), (1..=11).collect::<Vec<_>>());
        let (a, b) = (game.body.teams[0][0], game.body.teams[1][0]);
        game.body.apart = vec![(a, b)];
        game.body.locked = game.body.teams[1]
            .iter()
            .copied()
            .filter(|user| *user != waiting)
            .collect();
        game.body.locked.insert(b);
        if b != waiting {
            assert!(game.body.assign(a, 1).is_err());
        }
        assert_eq!(everybody(&game.body), (1..=11).collect::<Vec<_>>());
        assert_eq!(game.body.assign(999, 1), Err(NOT_IN));
        assert_eq!(game.body.assign(a, 2), Err(NO_TEAM));
    }

    #[test]
    fn leaving_removes_every_trace() {
        let mut game = game(6, 10);
        press(&mut game, 100, "shuffle").unwrap();
        game.body.appoint(1).unwrap();
        press(&mut game, 1, "ready").unwrap();
        press(&mut game, 1, "leave").unwrap();
        assert!(
            !serde_json::to_string(&game.body.teams)
                .unwrap()
                .contains("[1,")
                && game.body.captains == [None, None]
                && game.body.ready.is_empty()
        );
        assert!(!everybody(&game.body).contains(&1));
        press(&mut game, 2, "watch").unwrap();
        assert!(game.body.spectators == [2] && !game.body.players.contains(&2));
        assert!(press(&mut game, 2, "ready").is_err());
    }

    #[test]
    fn captains_take_turns_with_maps() {
        let mut game = game(4, 10);
        assert!(press(&mut game, 100, "veto").is_err());
        press(&mut game, 100, "shuffle").unwrap();
        let (first, second) = (game.body.teams[0][0], game.body.teams[1][0]);
        game.body.appoint(first).unwrap();
        game.body.appoint(second).unwrap();
        press(&mut game, 100, "veto").unwrap();
        let choose = |game: &mut Activity<Match>, user, map: &str| {
            Match::press(game, &person(user), "map", &[map.to_owned()])
        };
        assert!(choose(&mut game, second, "A").is_err());
        for (user, map) in [(first, "A"), (second, "B"), (first, "C"), (second, "D")] {
            choose(&mut game, user, map).unwrap();
        }
        assert_eq!(game.body.maps, ["E"]);
        assert!(choose(&mut game, first, "E").is_err());
    }

    #[test]
    fn mentions_are_found_once() {
        assert_eq!(mentioned("<@1> <@!2>, <@1> <@&3> <@4 x@5"), [1, 2]);
    }

    #[test]
    fn a_match_can_be_stored_at_any_point() {
        let mut game = game(4, 10);
        press(&mut game, 100, "shuffle").unwrap();
        press(&mut game, 100, "veto").unwrap();
        let text = serde_json::to_string(&game.body).unwrap();
        assert_eq!(serde_json::from_str::<Match>(&text).unwrap(), game.body);
        assert_eq!(Match::render(&game, Locale::Vi).rows.len(), 3);
    }

    #[test]
    fn nobody_has_the_number_zero() {
        assert_eq!(super::mentioned("<@0> <@!5> <@5> <@00>"), [5]);
    }

    #[test]
    fn typed_names_are_noticed() {
        assert!(unknown_names("<@1> <@!2>, <@3> và <@4>").is_empty());
        assert_eq!(unknown_names("Tuấn, <@1>, Lan"), ["Tuấn", "Lan"]);
        assert_eq!(unknown_names("<@1> Lan"), ["Lan"]);
    }

    #[test]
    fn maps_are_chosen_again_after_a_shuffle_and_before_the_end() {
        let mut game = game(4, 10);
        game.body.sizes = vec![2, 2];
        game.body.captains = vec![None, None];
        game.body.pool = ["A", "B", "C"].map(String::from).to_vec();
        game.body.shuffle().unwrap();
        game.body.captains[0] = Some(game.body.teams[0][0]);
        game.body.start_veto().unwrap();
        let host = person(game.creator);
        let map = [String::from("A")];
        let captain = person(game.body.captains[0].unwrap());
        Match::press(&mut game, &captain, "map", &map).unwrap();
        assert_eq!(Match::press(&mut game, &host, "final", &[]), Err(CHOOSING));
        assert_eq!(Match::press(&mut game, &host, "swap", &[]), Err(CHOOSING));
        Match::press(&mut game, &host, "shuffle", &[]).unwrap();
        assert!(game.body.veto.as_ref().unwrap().done.is_empty());
        // The captain leads whatever team they are in now.
        assert_eq!(game.body.captains.iter().flatten().count(), 1);
    }
}
