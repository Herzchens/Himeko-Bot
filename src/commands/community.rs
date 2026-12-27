//! Polls, votes, suggestions and giveaways.

use std::time::Duration;

use himeko_core::policy::Feature;
use serenity::all::{
    AutoArchiveDuration, ChannelId, CreateMessage, CreatePoll, CreatePollAnswer, CreateThread,
};

use super::run;
use crate::app::now;
use crate::boards::community::{Giveaway, Poll, Status, Suggestion, Vote, people};
use crate::boards::{close, direct, directs, ends, start, started};
use crate::call::{Answer, Call, Failure, Reply, shorten};
use crate::registry::{Choice, Kind, Opt, Spec};

const STATUSES: &[Choice] = &[
    ("open", "Đang lấy ý kiến", "Open"),
    ("reviewing", "Đang xem xét", "Under review"),
    ("planned", "Sẽ làm", "Planned"),
    ("done", "Đã làm", "Done"),
    ("rejected", "Không làm", "Rejected"),
];
const QUESTION: Opt = Opt::new("question", Kind::Text(250), "Câu hỏi", "Question").required();
const OPTIONS: Opt = Opt::new(
    "options",
    Kind::Text(1000),
    "2 đến 10 lựa chọn, ví dụ: phở | bún | cơm",
    "2 to 10 options, such as: pho | noodles | rice",
)
.required();
const DURATION: Opt = Opt::new(
    "duration",
    Kind::Text(20),
    "Ví dụ 30m, 2h, 3d",
    "Such as 30m, 2h, 3d",
);
const ROLE: Opt = Opt::new(
    "role",
    Kind::Role,
    "Chỉ dành cho một vai trò",
    "Only for one role",
);
const MULTIPLE: Opt = Opt::new(
    "multiple",
    Kind::Boolean,
    "Được chọn nhiều mục",
    "Several may be chosen",
);
const NUMBER: Opt = Opt::new(
    "id",
    Kind::Integer(1, i64::MAX >> 11),
    "Số ở cuối mục, sau dấu #",
    "The number after # at the bottom",
)
.required();

const fn act(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Community, vi, en, run)
        .in_server()
        .changes()
        .private()
}

pub const COMMANDS: &[Spec] = &[
    act(
        "poll create",
        "Tạo bình chọn có nút bấm",
        "Start a poll with buttons",
        run!(poll),
    )
    .options(&[QUESTION, OPTIONS, DURATION, MULTIPLE, ROLE]),
    act(
        "poll native",
        "Tạo bình chọn kiểu có sẵn của Discord",
        "Start one of Discord's own polls",
        run!(native),
    )
    .options(&[
        QUESTION,
        OPTIONS,
        Opt::new(
            "hours",
            Kind::Integer(1, 768),
            "Số giờ, mặc định 24",
            "Hours, 24 by default",
        ),
        MULTIPLE,
    ]),
    act(
        "poll close",
        "Kết thúc bình chọn",
        "End a poll",
        run!(poll_close),
    )
    .options(&[NUMBER]),
    act(
        "vote create",
        "Tạo biểu quyết đồng ý hoặc phản đối",
        "Start a yes or no vote",
        run!(vote),
    )
    .options(&[
        QUESTION,
        DURATION,
        Opt::new(
            "quorum",
            Kind::Integer(1, 100_000),
            "Số phiếu tối thiểu, mặc định 1",
            "Votes needed, 1 by default",
        ),
        Opt::new(
            "approval",
            Kind::Integer(1, 100),
            "Tỉ lệ đồng ý cần có, mặc định 51",
            "Percent in favour needed, 51 by default",
        ),
        ROLE,
    ]),
    act(
        "vote close",
        "Kết thúc biểu quyết",
        "End a vote",
        run!(vote_close),
    )
    .options(&[NUMBER]),
    act(
        "suggest",
        "Gửi góp ý cho máy chủ",
        "Suggest something for this server",
        run!(suggest),
    )
    .options(&[Opt::new("text", Kind::Text(1500), "Góp ý của bạn", "Your suggestion").required()]),
    act(
        "suggestion channel",
        "Chọn kênh nhận góp ý",
        "Choose where suggestions go",
        run!(suggestion_channel),
    )
    .managers()
    .options(&[Opt::new(
        "channel",
        Kind::Channel,
        "Để trống để tắt",
        "Leave empty to switch off",
    )]),
    act(
        "suggestion status",
        "Cập nhật và phản hồi một góp ý",
        "Decide on and answer a suggestion",
        run!(suggestion_status),
    )
    .managers()
    .options(&[
        NUMBER,
        Opt::new("status", Kind::Text(10), "Trạng thái", "Status")
            .required()
            .choices(STATUSES),
        Opt::new("feedback", Kind::Text(1000), "Phản hồi", "Feedback"),
    ]),
    act(
        "giveaway start",
        "Tạo giveaway",
        "Start a giveaway",
        run!(giveaway),
    )
    .managers()
    .options(&[
        Opt::new("prize", Kind::Text(200), "Phần thưởng", "Prize").required(),
        DURATION.required(),
        Opt::new(
            "winners",
            Kind::Integer(1, 50),
            "Số người trúng, mặc định 1",
            "Winners, 1 by default",
        ),
        ROLE,
    ]),
    act(
        "giveaway end",
        "Quay thưởng ngay",
        "Draw the winners now",
        run!(giveaway_end),
    )
    .options(&[NUMBER]),
    act(
        "giveaway reroll",
        "Quay lại người khác",
        "Draw somebody else",
        run!(reroll),
    )
    .options(&[
        NUMBER,
        Opt::new(
            "count",
            Kind::Integer(1, 50),
            "Bao nhiêu người, mặc định 1",
            "How many, 1 by default",
        ),
    ]),
];

fn options(call: &Call, longest: usize) -> Result<Vec<String>, Failure> {
    let mut options: Vec<String> = Vec::new();
    for option in crate::call::pieces(call.text("options").unwrap_or_default()) {
        if !options.contains(&option) {
            options.push(option);
        }
    }
    if !(2..=10).contains(&options.len()) {
        return Err(Failure::refuse(call.say(
            "Cần 2 đến 10 lựa chọn khác nhau, ví dụ: `phở | bún | cơm`.",
            "Give 2 to 10 different options, for example `pho | noodles | rice`.",
        )));
    }
    if let Some(long) = options
        .iter()
        .find(|option| option.chars().count() > longest)
    {
        return Err(Failure::refuse(format!(
            "{} {longest}: {}",
            call.say("Mỗi lựa chọn dài tối đa", "The longest option length is"),
            shorten(long, 100)
        )));
    }
    Ok(options)
}

fn question(call: &Call) -> Result<String, Failure> {
    let text = call.text("question").unwrap_or_default().trim();
    if text.is_empty() {
        return Err(Failure::refuse(
            call.say("Câu hỏi đang trống.", "The question is empty."),
        ));
    }
    Ok(text.to_owned())
}

async fn poll(call: &Call) -> Answer {
    let body = Poll {
        question: question(call)?,
        options: options(call, 80)?,
        multiple: call.boolean("multiple").unwrap_or(false),
        role: call.role("role"),
    };
    let closes = call
        .text("duration")
        .map(|_| ends(call, "duration", 0))
        .transpose()?;
    started(call, body, closes).await
}

async fn native(call: &Call) -> Answer {
    let answers = options(call, 55)?
        .into_iter()
        .map(|option| CreatePollAnswer::new().text(option))
        .collect();
    let hours = u64::try_from(call.integer("hours").unwrap_or(24)).unwrap_or(24);
    let mut poll = CreatePoll::new()
        .question(question(call)?)
        .answers(answers)
        .duration(Duration::from_secs(hours * 3600));
    if call.boolean("multiple").unwrap_or(false) {
        poll = poll.allow_multiselect();
    }
    call.channel
        .send_message(&call.context.http, CreateMessage::new().poll(poll))
        .await?;
    Ok(Reply::text(call.say("Đã tạo.", "Created.")))
}

fn number(call: &Call) -> i64 {
    call.integer("id").unwrap_or_default()
}

async fn poll_close(call: &Call) -> Answer {
    close::<Poll>(call, number(call)).await
}

async fn vote(call: &Call) -> Answer {
    let body = Vote {
        question: question(call)?,
        role: call.role("role"),
        quorum: usize::try_from(call.integer("quorum").unwrap_or(1)).unwrap_or(1),
        approval: u8::try_from(call.integer("approval").unwrap_or(51)).unwrap_or(51),
    };
    let closes = ends(call, "duration", 86_400)?;
    started(call, body, Some(closes)).await
}

async fn vote_close(call: &Call) -> Answer {
    close::<Vote>(call, number(call)).await
}

async fn suggest(call: &Call) -> Answer {
    let server = call.server()?;
    let Some(channel) = call
        .settings()
        .await?
        .suggestion_channel
        .filter(|channel| crate::gateway::has_channel(&call.context, server, *channel))
    else {
        return Err(Failure::refuse(call.say(
            "Máy chủ chưa mở kênh góp ý.",
            "This server does not take suggestions yet.",
        )));
    };
    let text = call.text("text").unwrap_or_default().trim().to_owned();
    if text.is_empty() {
        return Err(Failure::refuse(
            call.say("Góp ý đang trống.", "The suggestion is empty."),
        ));
    }
    let title = shorten(&text.replace('\n', " "), 90);
    let channel = ChannelId::new(channel);
    let (id, message) = start(
        call,
        channel,
        Suggestion {
            text,
            status: Status::Open,
            feedback: String::new(),
        },
        None,
    )
    .await?;
    let thread = CreateThread::new(title).auto_archive_duration(AutoArchiveDuration::OneWeek);
    // Without permission for threads, the suggestion is still useful.
    if let Err(error) = channel
        .create_thread_from_message(&call.context.http, message, thread)
        .await
    {
        tracing::info!(%error, "cannot open a thread for a suggestion");
    }
    Ok(Reply::text(format!(
        "{} **#{id}** <#{channel}>",
        call.say("Đã gửi góp ý", "Your suggestion was sent:")
    )))
}

async fn suggestion_channel(call: &Call) -> Answer {
    let channel = call.channel_arg("channel");
    call.app
        .change_server(call.server()?.get(), move |settings| {
            settings.suggestion_channel = channel
        })
        .await?;
    Ok(Reply::text(match channel {
        Some(channel) => format!(
            "{} <#{channel}>. {}",
            call.say("Góp ý sẽ được đăng ở", "Suggestions will be posted in"),
            call.say(
                "Mọi người gửi bằng `/suggest`.",
                "People send them with `/suggest`."
            )
        ),
        None => call
            .say("Đã tắt góp ý.", "Suggestions are off now.")
            .to_owned(),
    }))
}

async fn suggestion_status(call: &Call) -> Answer {
    let status = call
        .text("status")
        .and_then(Status::from_name)
        .unwrap_or(Status::Open);
    let feedback = call.text("feedback").map(str::to_owned);
    let board = direct::<Suggestion, _>(call, number(call), move |board, _| {
        board.body.status = status;
        if let Some(feedback) = feedback {
            board.body.feedback = feedback;
        }
        // A decision can be taken back.
        board.open = status.takes_votes();
        Ok(())
    })
    .await?;
    Ok(Reply::text(format!(
        "#{}: {}",
        board.id,
        status.text(call.locale)
    )))
}

async fn giveaway(call: &Call) -> Answer {
    let prize = call.text("prize").unwrap_or_default().trim();
    if prize.is_empty() {
        return Err(Failure::refuse(
            call.say("Phần thưởng đang trống.", "The prize is empty."),
        ));
    }
    let body = Giveaway {
        prize: prize.to_owned(),
        winners: usize::try_from(call.integer("winners").unwrap_or(1)).unwrap_or(1),
        role: call.role("role"),
        drawn: None,
        replaced: Vec::new(),
        latest: Vec::new(),
        displaced: Vec::new(),
    };
    let closes = ends(call, "duration", 86_400)?;
    started(call, body, Some(closes)).await
}

async fn giveaway_end(call: &Call) -> Answer {
    close::<Giveaway>(call, number(call)).await
}

async fn reroll(call: &Call) -> Answer {
    let count = usize::try_from(call.integer("count").unwrap_or(1)).unwrap_or(1);
    let before = now();
    let board = direct::<Giveaway, _>(call, number(call), move |board, by| {
        if !directs(board, by) {
            return Err(crate::boards::NOT_YOURS);
        }
        // Still being told about: the first draw comes first.
        if board.open && board.closes.is_none_or(|closes| closes > before) {
            return Err((
                "Giveaway này chưa kết thúc.",
                "This giveaway has not ended yet.",
            ));
        }
        Giveaway::reroll(board, by, count)
    })
    .await?;
    let board = crate::boards::only_present(call, board).await?;
    let new = &board.body.latest;
    if new.is_empty() {
        return Err(Failure::refuse(call.say(
            "Không còn ai khác để quay: những người còn lại đã rời máy chủ.",
            "There is nobody else left to draw: the others have left the server.",
        )));
    }
    let mut news = Reply::text(format!(
        "🎉 {} **{}**: {}",
        call.say("Quay lại", "Drawn again:"),
        shorten(&board.body.prize, 200),
        people(new)
    ));
    news.mentions = new.iter().map(|user| (*user).into()).collect();
    ChannelId::new(board.channel)
        .send_message(&call.context.http, crate::gateway::message(news))
        .await?;
    Ok(Reply::text(call.say("Đã quay lại.", "Drawn again.")))
}
