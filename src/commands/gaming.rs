//! Custom matches, teams and maps.

use std::collections::BTreeSet;

use himeko_core::maps::{self, Series};
use himeko_core::policy::Feature;
use himeko_core::settings::Locale;
use himeko_store::Activity;
use serenity::all::{ChannelId, Permissions, UserId};

use super::run;
use super::voice::companions;
use crate::boards::matches::{Match, first_maps, mentioned, unknown_names};
use crate::boards::{CLOSED, NOT_YOURS, Said, close, direct, directs, started};
use crate::call::{Answer, Call, Failure, Reply};
use crate::gateway::member_in;
use crate::registry::{Choice, Kind, Opt, Spec};

/// What V1 played. A server can set its own list.
const VALORANT: &[&str] = &[
    "Abyss", "Ascent", "Bind", "Breeze", "Fracture", "Haven", "Icebox", "Lotus", "Pearl", "Split",
    "Sunset",
];
const SERIES: &[Choice] = &[
    ("bo1", "Một map", "One map"),
    ("bo3", "BO3", "Best of 3"),
    ("bo5", "BO5", "Best of 5"),
];
const ACTIONS: &[Choice] = &[
    ("move", "Chuyển vào một đội", "Move to a team"),
    ("captain", "Làm đội trưởng", "Make captain"),
    ("lock", "Giữ nguyên đội khi chia lại", "Keep in their team"),
    ("unlock", "Bỏ giữ đội", "Release from their team"),
    ("add", "Thêm vào trận", "Add to the match"),
    ("remove", "Bỏ khỏi trận", "Remove from the match"),
];

const NUMBER: Opt = Opt::new(
    "id",
    Kind::Integer(1, i64::MAX >> 11),
    "Số ở cuối bảng, sau dấu #",
    "The number after # at the bottom",
)
.required();
const PEOPLE: Opt = Opt::new(
    "add",
    Kind::Text(1000),
    "Nhắc tên những người thêm vào",
    "Mention people to add",
);
const WITHOUT: Opt = Opt::new(
    "without",
    Kind::Text(1000),
    "Nhắc tên những người không chơi",
    "Mention people who do not play",
);
const FROM_VOICE: Opt = Opt::new(
    "voice",
    Kind::Boolean,
    "Lấy người trong kênh thoại của bạn",
    "Take the people in your voice channel",
);
const APART: Opt = Opt::new(
    "apart",
    Kind::Text(1000),
    "Tách từng cặp: @a @b, @c @d",
    "Keep pairs apart: @a @b, @c @d",
);
const GAME: Opt = Opt::new("game", Kind::Text(60), "Tên game", "Name of the game").required();

const fn act(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Gaming, vi, en, run)
        .in_server()
        .changes()
        .private()
}

pub const COMMANDS: &[Spec] = &[
    act(
        "makecustom",
        "Chia đội đấu custom VALORANT",
        "Set up a VALORANT custom match",
        run!(make_custom),
    )
    .options(&[
        FROM_VOICE,
        PEOPLE,
        WITHOUT,
        Opt::new(
            "limit",
            Kind::Integer(2, 100),
            "Số người chơi tối đa, mặc định 10",
            "Most players, 10 by default",
        ),
        APART,
        Opt::new("series", Kind::Text(3), "Bao nhiêu map", "How many maps").choices(SERIES),
    ]),
    act(
        "match create",
        "Tạo sảnh cho một trận bất kỳ",
        "Set up a match in any game",
        run!(create),
    )
    .options(&[
        GAME,
        Opt::new("mode", Kind::Text(60), "Chế độ chơi", "Game mode"),
        Opt::new(
            "teams",
            Kind::Integer(2, 10),
            "Số đội, mặc định 2",
            "Number of teams, 2 by default",
        ),
        Opt::new(
            "sizes",
            Kind::Text(60),
            "Số người mỗi đội, ví dụ 5 hoặc 3,3,2",
            "Players in each team, such as 5 or 3,3,2",
        ),
        FROM_VOICE,
        PEOPLE,
        WITHOUT,
        APART,
        Opt::new("series", Kind::Text(3), "Bao nhiêu map", "How many maps").choices(SERIES),
    ]),
    act(
        "match player",
        "Chỉnh một người trong trận",
        "Change one player of a match",
        run!(player),
    )
    .options(&[
        NUMBER,
        Opt::new("user", Kind::User, "Ai", "Who").required(),
        Opt::new("action", Kind::Text(10), "Làm gì", "What to do")
            .required()
            .choices(ACTIONS),
        Opt::new(
            "team",
            Kind::Integer(1, 10),
            "Đội số mấy, khi chuyển đội",
            "Which team, when moving",
        ),
    ]),
    act(
        "match apart",
        "Tách hai người ra hai đội",
        "Keep two players in different teams",
        run!(apart),
    )
    .options(&[
        NUMBER,
        Opt::new("first", Kind::User, "Người thứ nhất", "First player").required(),
        Opt::new("second", Kind::User, "Người thứ hai", "Second player").required(),
    ]),
    act(
        "match exclude",
        "Bỏ vài map khỏi trận này",
        "Leave maps out of this match",
        run!(exclude),
    )
    .options(&[
        NUMBER,
        Opt::new(
            "maps",
            Kind::Text(500),
            "Cách nhau bằng dấu phẩy, để trống để bỏ hết",
            "Separated by commas, empty for none",
        ),
    ]),
    act(
        "match move",
        "Đưa các đội vào kênh thoại riêng",
        "Move the teams to voice channels",
        run!(move_teams),
    )
    .options(&[
        NUMBER,
        Opt::new(
            "first",
            Kind::Channel,
            "Kênh cho đội 1",
            "Channel for team 1",
        )
        .required(),
        Opt::new(
            "second",
            Kind::Channel,
            "Kênh cho đội 2",
            "Channel for team 2",
        )
        .required(),
    ]),
    act("match close", "Đóng sảnh", "Close a match", run!(end)).options(&[NUMBER]),
    Spec::new(
        "maps list",
        Feature::Gaming,
        "Xem danh sách map",
        "See the maps of a game",
        run!(list),
    )
    .in_server()
    .options(&[GAME]),
    Spec::new(
        "maps random",
        Feature::Gaming,
        "Chọn map ngẫu nhiên",
        "Choose random maps",
        run!(random),
    )
    .in_server()
    .options(&[
        GAME,
        Opt::new("series", Kind::Text(3), "Bao nhiêu map", "How many maps").choices(SERIES),
        Opt::new(
            "without",
            Kind::Text(500),
            "Trừ những map này",
            "Except these maps",
        ),
    ]),
    act(
        "maps set",
        "Đặt danh sách map của một game",
        "Set the maps of a game",
        run!(set),
    )
    .managers()
    .options(&[
        GAME,
        Opt::new(
            "maps",
            Kind::Text(1500),
            "Cách nhau bằng dấu phẩy, để trống để về mặc định",
            "Separated by commas, empty for the default",
        ),
    ]),
];

fn split(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for part in text
        .split([',', '\n', ';'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if !found.iter().any(|known| known.eq_ignore_ascii_case(part)) {
            found.push(part.to_owned());
        }
    }
    found
}

fn series(call: &Call) -> Series {
    match call.text("series") {
        Some("bo3") => Series::Bo3,
        Some("bo5") => Series::Bo5,
        _ => Series::Bo1,
    }
}

async fn pool(call: &Call, game: &str) -> Result<Vec<String>, Failure> {
    let own = call
        .settings()
        .await?
        .maps
        .get(&game.trim().to_lowercase())
        .cloned();
    Ok(match own {
        Some(maps) => maps,
        None if game.trim().eq_ignore_ascii_case("valorant") => {
            VALORANT.iter().map(|map| (*map).to_owned()).collect()
        }
        None => Vec::new(),
    })
}

/// People from the voice channel and by name, without bots.
fn gather(call: &Call, voice: bool) -> Result<Vec<u64>, Failure> {
    let mut people = if voice { companions(call)? } else { Vec::new() };
    people.extend(mentioned(call.text("add").unwrap_or_default()));
    let without = mentioned(call.text("without").unwrap_or_default());
    let typed: Vec<String> = ["add", "without"]
        .into_iter()
        .flat_map(|name| unknown_names(call.text(name).unwrap_or_default()))
        .collect();
    if !typed.is_empty() {
        return Err(Failure::refuse(format!(
            "{} {}. {}",
            call.say("Mình không nhận ra:", "I did not recognise:"),
            crate::call::shorten(&himeko_core::greeting::escape(&typed.join(", ")), 500),
            call.say("Hãy gõ @ rồi chọn tên.", "Type @ and pick the name.")
        )));
    }
    let guild = call.context.cache.guild(call.server()?);
    let mut seen = BTreeSet::new();
    people.retain(|user| {
        let bot = guild
            .as_ref()
            .and_then(|guild| guild.members.get(&UserId::new(*user)))
            .is_some_and(|member| member.user.bot);
        !bot && !without.contains(user) && seen.insert(*user)
    });
    if people.len() > himeko_core::teams::MAX_PLAYERS {
        return Err(Failure::refuse(
            call.say("Tối đa 100 người.", "At most 100 people."),
        ));
    }
    Ok(people)
}

fn pairs(call: &Call) -> Result<Vec<(u64, u64)>, Failure> {
    call.text("apart")
        .unwrap_or_default()
        .split([',', ';', '\n'])
        .filter(|part| !part.trim().is_empty())
        .map(|part| match mentioned(part)[..] {
            [a, b] => Ok((a, b)),
            _ => Err(Failure::refuse(call.say(
                "Mỗi cặp cần tách gồm đúng hai người, các cặp cách nhau bằng dấu phẩy.",
                "Each pair needs exactly two people, with commas between pairs.",
            ))),
        })
        .collect()
}

fn refused(call: &Call, (vi, en): Said) -> Failure {
    Failure::refuse(call.say(vi, en))
}

async fn make_custom(call: &Call) -> Answer {
    let players = gather(call, call.boolean("voice").unwrap_or(true))?;
    if players.len() < 2 {
        return Err(Failure::refuse(call.say(
            "Cần ít nhất 2 người chơi.",
            "At least 2 players are needed.",
        )));
    }
    let most = usize::try_from(call.integer("limit").unwrap_or(10)).unwrap_or(10);
    let mut body = Match {
        game: "VALORANT".into(),
        mode: "Custom".into(),
        names: vec![
            call.say("⚔️ Tấn công", "⚔️ Attackers").into(),
            call.say("🛡️ Phòng thủ", "🛡️ Defenders").into(),
        ],
        pool: pool(call, "valorant").await?,
        ..empty(players, vec![1, 1], Some(most), pairs(call)?, series(call))
    };
    body.shuffle().map_err(|why| refused(call, why))?;
    first_maps(&mut body);
    started(call, body, None).await
}

fn empty(
    players: Vec<u64>,
    sizes: Vec<usize>,
    even_up_to: Option<usize>,
    apart: Vec<(u64, u64)>,
    series: Series,
) -> Match {
    Match {
        game: String::new(),
        mode: String::new(),
        players,
        spectators: Vec::new(),
        ready: BTreeSet::new(),
        captains: vec![None; sizes.len()],
        sizes,
        even_up_to,
        names: Vec::new(),
        teams: Vec::new(),
        reserve: Vec::new(),
        locked: BTreeSet::new(),
        apart,
        pool: Vec::new(),
        excluded: Vec::new(),
        series,
        maps: Vec::new(),
        veto: None,
        last: false,
    }
}

async fn create(call: &Call) -> Answer {
    let wrong = || {
        Failure::refuse(call.say(
            "Số người mỗi đội viết như 5 hoặc 3,3,2; tối đa 10 đội và 100 người.",
            "Write team sizes as 5 or 3,3,2; at most 10 teams and 100 people.",
        ))
    };
    let teams = usize::try_from(call.integer("teams").unwrap_or(2)).unwrap_or(2);
    let sizes: Vec<usize> = call
        .text("sizes")
        .unwrap_or_default()
        .split([',', '/', ' '])
        .filter(|size| !size.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| wrong())?;
    let (sizes, even) = match sizes[..] {
        [] => (vec![1; teams], Some(himeko_core::teams::MAX_PLAYERS)),
        [each] => (vec![each; teams], None),
        _ => (sizes, None),
    };
    if sizes.len() > 10
        || sizes.contains(&0)
        || sizes
            .iter()
            .try_fold(0_usize, |sum, size| sum.checked_add(*size))
            .is_none_or(|sum| sum > himeko_core::teams::MAX_PLAYERS)
    {
        return Err(wrong());
    }
    let game = call.text("game").unwrap_or_default().trim().to_owned();
    let body = Match {
        pool: pool(call, &game).await?,
        game,
        mode: call.text("mode").unwrap_or_default().trim().to_owned(),
        ..empty(
            gather(call, call.boolean("voice").unwrap_or(false))?,
            sizes,
            even,
            pairs(call)?,
            series(call),
        )
    };
    started(call, body, None).await
}

/// Changes a match on behalf of its host.
async fn host(
    call: &Call,
    act: impl FnOnce(&mut Match) -> Result<(), Said> + Send + 'static,
) -> Result<Activity<Match>, Failure> {
    direct::<Match, _>(
        call,
        call.integer("id").unwrap_or_default(),
        move |board, by| {
            if !directs(board, by) {
                return Err(NOT_YOURS);
            }
            if board.body.last || !board.open {
                return Err(CLOSED);
            }
            act(&mut board.body)
        },
    )
    .await
}

fn changed(call: &Call) -> Reply {
    Reply::text(call.say("Đã cập nhật.", "Updated."))
}

async fn player(call: &Call) -> Answer {
    let user = call.user_arg("user").unwrap_or_default();
    let team = call
        .integer("team")
        .and_then(|team| usize::try_from(team - 1).ok());
    let action = call.text("action").unwrap_or_default().to_owned();
    host(call, move |game| match action.as_str() {
        "move" => game.assign(
            user,
            team.ok_or(("Bạn chọn đội số mấy nhé.", "Please say which team."))?,
        ),
        "captain" => game.appoint(user),
        "lock" => {
            if !game.teams.iter().any(|team| team.contains(&user)) {
                return Err(("Người đó chưa ở đội nào.", "That person is not in a team."));
            }
            game.locked.insert(user);
            Ok(())
        }
        "unlock" => {
            game.locked.remove(&user);
            Ok(())
        }
        "add" => game.add(user),
        _ => {
            game.remove(user);
            Ok(())
        }
    })
    .await?;
    Ok(changed(call))
}

async fn apart(call: &Call) -> Answer {
    let (first, second) = (
        call.user_arg("first").unwrap_or_default(),
        call.user_arg("second").unwrap_or_default(),
    );
    if first == second {
        return Err(Failure::refuse(call.say(
            "Cần hai người khác nhau.",
            "Two different people are needed.",
        )));
    }
    host(call, move |game| {
        if game.apart.len() >= 100 {
            return Err(("Quá nhiều cặp cần tách.", "There are too many pairs."));
        }
        game.apart.push((first, second));
        // Teams that were made already have to respect it, too.
        if game
            .teams
            .iter()
            .any(|team| team.contains(&first) && team.contains(&second))
        {
            game.shuffle()
        } else {
            Ok(())
        }
    })
    .await?;
    Ok(changed(call))
}

async fn exclude(call: &Call) -> Answer {
    let maps = split(call.text("maps").unwrap_or_default());
    let game = host(call, move |game| {
        let known = |map: &String| game.pool.iter().any(|own| own.eq_ignore_ascii_case(map));
        if !maps.iter().all(known) {
            return Err((
                "Trận này không có map đó. Xem các map bằng `/maps list`.",
                "This match has no such map. `/maps list` shows them.",
            ));
        }
        game.excluded = maps;
        Ok(())
    })
    .await?;
    let left = game.body.excluded.join(", ");
    Ok(Reply::text(format!(
        "{} {}. {}",
        call.say("Map bị loại:", "Maps left out:"),
        if left.is_empty() {
            call.say("không có", "none")
        } else {
            &left
        },
        call.say(
            "Áp dụng khi quay hoặc cấm chọn map lần tới.",
            "It counts the next time maps are drawn or chosen."
        )
    )))
}

/// Discord's own permission decides who may move people.
async fn move_teams(call: &Call) -> Answer {
    let server = call.server()?;
    let channels = [
        call.channel_arg("first").unwrap_or_default(),
        call.channel_arg("second").unwrap_or_default(),
    ]
    .map(ChannelId::new);
    let owner = call.app.policy.get().is_owner(call.actor.user);
    let mut may = true;
    for channel in channels {
        may &= owner
            || member_in(&call.context, server, channel, call.user_id())
                .await
                .is_some_and(|(_, permissions)| {
                    permissions.contains(Permissions::MOVE_MEMBERS | Permissions::CONNECT)
                });
    }
    if !may {
        return Err(Failure::refuse(call.say(
            "Bạn cần quyền Di chuyển thành viên ở cả hai kênh thoại.",
            "You need the Move Members permission in both voice channels.",
        )));
    }
    let id = u64::try_from(call.integer("id").unwrap_or_default()).unwrap_or_default();
    let game = call
        .app
        .store
        .activity::<Match>(himeko_store::Kind::Lobby, id)
        .await?
        .filter(|game| game.server == server.get());
    let Some(game) = game else {
        return Err(Failure::refuse(
            call.say("Không có trận đó.", "There is no such match."),
        ));
    };
    if game.body.teams.len() != 2 {
        return Err(Failure::refuse(
            call.say("Cần đúng hai đội đã chia.", "Exactly two teams are needed."),
        ));
    }
    let in_voice: BTreeSet<u64> = call
        .context
        .cache
        .guild(server)
        .map(|guild| {
            guild
                .voice_states
                .values()
                .filter(|state| state.channel_id.is_some())
                .map(|state| state.user_id.get())
                .collect()
        })
        .unwrap_or_default();
    let (mut moved, mut absent, mut failed) = (0, Vec::new(), Vec::new());
    for (team, channel) in game.body.teams.iter().zip(channels) {
        for user in team {
            if !in_voice.contains(user) {
                absent.push(*user);
                continue;
            }
            match server
                .move_member(&call.context.http, UserId::new(*user), channel)
                .await
            {
                Ok(_) => moved += 1,
                Err(error) => {
                    tracing::info!(%error, "cannot move a player");
                    failed.push(*user);
                }
            }
        }
    }
    let mut text = format!("{} {moved}", call.say("Đã chuyển:", "Moved:"));
    for (users, vi, en) in [
        (absent, "Không ở kênh thoại nào:", "Not in a voice channel:"),
        (failed, "Không chuyển được:", "Could not be moved:"),
    ] {
        if !users.is_empty() {
            text.push_str(&format!(
                "\n{} {}",
                call.say(vi, en),
                crate::boards::community::people(&users)
            ));
        }
    }
    Ok(Reply::text(text))
}

async fn end(call: &Call) -> Answer {
    close::<Match>(call, call.integer("id").unwrap_or_default()).await
}

fn no_maps(call: &Call) -> Failure {
    Failure::refuse(call.say(
        "Chưa có danh sách map cho game này. Quản lý có thể thêm bằng `/maps set`.",
        "There are no maps for this game yet. A manager can add them with `/maps set`.",
    ))
}

async fn list(call: &Call) -> Answer {
    let game = call.text("game").unwrap_or_default();
    let maps = pool(call, game).await?;
    if maps.is_empty() {
        return Err(no_maps(call));
    }
    Ok(Reply::text(format!(
        "**{}** ({}): {}",
        himeko_core::greeting::escape(game),
        maps.len(),
        maps.join(", ")
    )))
}

async fn random(call: &Call) -> Answer {
    let game = call.text("game").unwrap_or_default();
    let maps = pool(call, game).await?;
    if maps.is_empty() {
        return Err(no_maps(call));
    }
    let without = split(call.text("without").unwrap_or_default());
    let series = series(call);
    let chosen = maps::random(&mut rand::rng(), &maps, &without, series).map_err(|_| {
        let left = maps
            .iter()
            .filter(|map| !without.iter().any(|no| no.eq_ignore_ascii_case(map)))
            .count();
        let (game, need) = (himeko_core::greeting::escape(game), series.maps());
        Failure::refuse(match call.locale {
            Locale::Vi => format!(
                "{game} chỉ còn {left} map, BO{need} cần {need}. Chọn ít ván hơn hoặc thêm map bằng `/maps set`."
            ),
            Locale::En => format!(
                "{game} has only {left} maps left; best of {need} needs {need}. Choose a shorter series or add maps with `/maps set`."
            ),
        })
    })?;
    Ok(Reply::text(format!("🗺️ **{}**", chosen.join("** → **"))))
}

async fn set(call: &Call) -> Answer {
    let game = call.text("game").unwrap_or_default().trim().to_lowercase();
    let maps = split(call.text("maps").unwrap_or_default());
    if maps.len() > 60 || maps.iter().any(|map| map.chars().count() > 60) {
        return Err(Failure::refuse(call.say(
            "Tối đa 60 map, mỗi tên dài tối đa 60 ký tự.",
            "At most 60 maps with names of at most 60 characters.",
        )));
    }
    let (count, name) = (maps.len(), game.clone());
    let settings = call
        .app
        .change_server(call.server()?.get(), move |settings| {
            if maps.is_empty() {
                settings.maps.remove(&game);
            } else if settings.maps.len() < 50 || settings.maps.contains_key(&game) {
                settings.maps.insert(game, maps);
            }
        })
        .await?;
    if count > 0 && !settings.maps.contains_key(&name) {
        return Err(Failure::refuse(call.say(
            "Máy chủ đã lưu map của 50 game. Bạn xóa bớt một game trước nhé.",
            "This server already keeps the maps of 50 games. Please remove one first.",
        )));
    }
    Ok(Reply::text(format!(
        "{} {count}.",
        call.say(
            "Đã lưu danh sách map. Số map:",
            "The maps were saved. How many:"
        )
    )))
}
