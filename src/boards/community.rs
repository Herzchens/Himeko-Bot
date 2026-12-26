//! Polls, votes, suggestions and giveaways.

use std::collections::BTreeSet;

use himeko_core::ballot::{self, Outcome, Rules};
use himeko_core::lottery;
use himeko_core::policy::Feature;
use himeko_core::settings::Locale;
use himeko_store::{Activity, Kind};
use serde::{Deserialize, Serialize};
use serenity::all::{ButtonStyle, CreateEmbed, CreateEmbedFooter, UserId};

use super::{Board, NOT_YOURS, Presser, Said, button, directs, eligible, rows};
use crate::call::Reply;

const NO_SUCH: Said = ("Không có lựa chọn đó.", "There is no such option.");

fn bar(part: usize, whole: usize) -> String {
    let filled = (part * 10).checked_div(whole).unwrap_or(0);
    format!(
        "{}{} {}%",
        "▰".repeat(filled),
        "▱".repeat(10 - filled),
        (part * 100 + whole / 2).checked_div(whole).unwrap_or(0)
    )
}

fn footer(id: u64, voters: usize, locale: Locale) -> CreateEmbedFooter {
    CreateEmbedFooter::new(format!(
        "#{id} · {} {voters}",
        locale.pick("Số người tham gia:", "People taking part:")
    ))
}

fn ends<T>(board: &Activity<T>, locale: Locale) -> String {
    match (board.open, board.closes) {
        (false, _) => format!("\n\n**{}**", locale.pick("Đã kết thúc", "Ended")),
        (true, Some(closes)) => format!("\n\n{} <t:{closes}:R>", locale.pick("Kết thúc", "Ends")),
        (true, None) => String::new(),
    }
}

fn only(role: Option<u64>, locale: Locale) -> String {
    role.map(|role| format!("\n{} <@&{role}>", locale.pick("Dành cho", "For")))
        .unwrap_or_default()
}

/// A vote that is gone could be a slip.
fn taken_back(board: &himeko_core::ballot::Ballots, user: u64) -> Option<Said> {
    (!board.contains_key(&user)).then_some((
        "Bạn đã rút phiếu. Bấm lại nếu muốn bầu.",
        "You took your vote back. Press again to vote.",
    ))
}

/// Clicking the same option again takes it back.
fn toggle(
    board: &mut himeko_core::ballot::Ballots,
    user: u64,
    option: u8,
    options: u8,
    multiple: bool,
) -> Result<(), Said> {
    let mut choice = board.get(&user).cloned().unwrap_or_default();
    if !choice.remove(&option) {
        if !multiple {
            choice.clear();
        }
        choice.insert(option);
    }
    ballot::cast(board, user, choice, options, multiple).map_err(|_| NO_SUCH)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poll {
    pub question: String,
    pub options: Vec<String>,
    pub multiple: bool,
    pub role: Option<u64>,
}

impl Poll {
    fn count(&self) -> u8 {
        u8::try_from(self.options.len()).unwrap_or(u8::MAX)
    }
}

impl Board for Poll {
    const KIND: Kind = Kind::Poll;
    const FEATURE: Feature = Feature::Community;

    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        _: &[String],
    ) -> Result<(), Said> {
        eligible(board.body.role, by)?;
        let option = action.parse().map_err(|_| NO_SUCH)?;
        toggle(
            &mut board.choices,
            by.user,
            option,
            board.body.count(),
            board.body.multiple,
        )
    }

    fn told(board: &Activity<Self>, user: u64) -> Option<Said> {
        taken_back(&board.choices, user)
    }

    fn finish(_: &mut Activity<Self>) {}

    fn render(board: &Activity<Self>, locale: Locale) -> Reply {
        let body = &board.body;
        let votes = ballot::tally(&board.choices, body.count());
        let mut text = String::new();
        for (option, count) in body.options.iter().zip(&votes) {
            text.push_str(&format!(
                "**{option}**\n{} ({count})\n",
                bar(*count, board.choices.len())
            ));
        }
        if body.multiple {
            text.push_str(locale.pick(
                "\n-# Được chọn nhiều mục",
                "\n-# Several options can be chosen",
            ));
        }
        text.push_str(&only(body.role, locale));
        text.push_str(&ends(board, locale));
        let embed = CreateEmbed::new()
            .title(crate::call::shorten(&body.question, 256))
            .description(text)
            .footer(footer(board.id, board.choices.len(), locale));
        let mut reply = Reply::embed(embed);
        if board.open {
            reply.rows = rows(
                body.options
                    .iter()
                    .enumerate()
                    .map(|(at, option)| {
                        button(
                            Self::KIND,
                            board.id,
                            &at.to_string(),
                            option,
                            ButtonStyle::Primary,
                        )
                    })
                    .collect(),
            );
        }
        reply
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vote {
    pub question: String,
    pub role: Option<u64>,
    pub quorum: usize,
    pub approval: u8,
}

impl Vote {
    pub fn outcome(board: &Activity<Self>) -> Outcome {
        ballot::decide(
            &board.choices,
            Rules {
                quorum: board.body.quorum,
                approval: board.body.approval,
            },
        )
    }
}

impl Board for Vote {
    const KIND: Kind = Kind::Vote;
    const FEATURE: Feature = Feature::Community;

    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        _: &[String],
    ) -> Result<(), Said> {
        eligible(board.body.role, by)?;
        toggle(
            &mut board.choices,
            by.user,
            action.parse().map_err(|_| NO_SUCH)?,
            3,
            false,
        )
    }

    fn told(board: &Activity<Self>, user: u64) -> Option<Said> {
        taken_back(&board.choices, user)
    }

    fn finish(_: &mut Activity<Self>) {}

    fn render(board: &Activity<Self>, locale: Locale) -> Reply {
        let body = &board.body;
        let votes = ballot::tally(&board.choices, 3);
        let mut text = format!(
            "✅ **{}** · ❌ **{}** · ⚪ **{}**\n",
            votes[0], votes[1], votes[2]
        );
        text.push_str(&match locale {
            Locale::Vi => format!(
                "Cần ít nhất {} phiếu và {}% đồng ý (không tính phiếu trắng).",
                body.quorum, body.approval
            ),
            Locale::En => format!(
                "Needs at least {} votes and {}% in favour, not counting those who abstain.",
                body.quorum, body.approval
            ),
        });
        text.push_str(&only(body.role, locale));
        text.push_str(&ends(board, locale));
        if !board.open {
            text.push_str(match Self::outcome(board) {
                Outcome::Approved => locale.pick("\n✅ **Thông qua**", "\n✅ **Approved**"),
                Outcome::Rejected => locale.pick("\n❌ **Không thông qua**", "\n❌ **Rejected**"),
                Outcome::NoQuorum => {
                    locale.pick("\n⚪ **Không đủ số phiếu**", "\n⚪ **Not enough votes**")
                }
            });
        }
        let embed = CreateEmbed::new()
            .title(crate::call::shorten(&body.question, 256))
            .description(text)
            .footer(footer(board.id, board.choices.len(), locale));
        let mut reply = Reply::embed(embed);
        if board.open {
            let options = [
                ("0", locale.pick("Đồng ý", "Yes"), ButtonStyle::Success),
                ("1", locale.pick("Phản đối", "No"), ButtonStyle::Danger),
                (
                    "2",
                    locale.pick("Phiếu trắng", "Abstain"),
                    ButtonStyle::Secondary,
                ),
            ];
            reply.rows = rows(
                options
                    .map(|(action, label, style)| {
                        button(Self::KIND, board.id, action, label, style)
                    })
                    .into(),
            );
        }
        reply
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Open,
    Reviewing,
    Planned,
    Done,
    Rejected,
}

impl Status {
    pub fn from_name(name: &str) -> Option<Self> {
        serde_json::from_value(name.into()).ok()
    }

    pub const fn text(self, locale: Locale) -> &'static str {
        match self {
            Self::Open => locale.pick("🟢 Đang lấy ý kiến", "🟢 Open"),
            Self::Reviewing => locale.pick("🔎 Đang xem xét", "🔎 Under review"),
            Self::Planned => locale.pick("📌 Sẽ làm", "📌 Planned"),
            Self::Done => locale.pick("✅ Đã làm", "✅ Done"),
            Self::Rejected => locale.pick("❌ Không làm", "❌ Rejected"),
        }
    }

    pub const fn takes_votes(self) -> bool {
        matches!(self, Self::Open | Self::Reviewing)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub text: String,
    pub status: Status,
    pub feedback: String,
}

impl Board for Suggestion {
    const KIND: Kind = Kind::Suggestion;
    const FEATURE: Feature = Feature::Community;

    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        _: &[String],
    ) -> Result<(), Said> {
        if !board.body.status.takes_votes() {
            return Err(super::CLOSED);
        }
        toggle(
            &mut board.choices,
            by.user,
            action.parse().map_err(|_| NO_SUCH)?,
            2,
            false,
        )
    }

    fn finish(_: &mut Activity<Self>) {}

    fn render(board: &Activity<Self>, locale: Locale) -> Reply {
        let (body, votes) = (&board.body, ballot::tally(&board.choices, 2));
        let mut embed = CreateEmbed::new()
            .title(format!(
                "{} #{}",
                locale.pick("Góp ý", "Suggestion"),
                board.id
            ))
            .description(&body.text)
            .field(
                locale.pick("Người gửi", "From"),
                format!("<@{}>", board.creator),
                true,
            )
            .field(
                locale.pick("Trạng thái", "Status"),
                body.status.text(locale),
                true,
            )
            .field(
                locale.pick("Phiếu", "Votes"),
                format!("👍 {} · 👎 {}", votes[0], votes[1]),
                true,
            );
        if !body.feedback.is_empty() {
            embed = embed.field(locale.pick("Phản hồi", "Feedback"), &body.feedback, false);
        }
        let mut reply = Reply::embed(embed);
        if board.open && body.status.takes_votes() {
            reply.rows = rows(vec![
                button(Self::KIND, board.id, "0", "👍", ButtonStyle::Secondary),
                button(Self::KIND, board.id, "1", "👎", ButtonStyle::Secondary),
            ]);
        }
        reply
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Giveaway {
    pub prize: String,
    pub winners: usize,
    pub role: Option<u64>,
    /// Everybody who was drawn, once the time is over.
    pub drawn: Option<Vec<u64>>,
    /// Drawn before, and replaced since.
    pub replaced: Vec<u64>,
    /// Those of `drawn` who came with the last draw.
    #[serde(default)]
    pub latest: Vec<u64>,
    /// Those who gave way in the last draw. They keep the prize when nobody
    /// else can have it.
    #[serde(default)]
    pub displaced: Vec<u64>,
}

impl Giveaway {
    /// Draws others for those who do not claim their prize.
    pub fn reroll(board: &mut Activity<Self>, by: &Presser, count: usize) -> Result<(), Said> {
        if !directs(board, by) {
            return Err(NOT_YOURS);
        }
        let Some(drawn) = board.body.drawn.clone() else {
            return Err((
                "Giveaway này chưa quay thưởng.",
                "This giveaway has not been drawn yet.",
            ));
        };
        let left: Vec<u64> = board
            .choices
            .keys()
            .copied()
            .filter(|user| !drawn.contains(user) && !board.body.replaced.contains(user))
            .collect();
        let count = count.min(drawn.len().max(1)).min(left.len());
        let new = lottery::draw(&mut rand::rng(), &left, count).map_err(|_| {
            (
                "Không còn ai khác để quay.",
                "There is nobody else left to draw.",
            )
        })?;
        let kept = drawn.len().saturating_sub(count);
        board.body.replaced.extend(&drawn[kept..]);
        board.body.displaced = drawn[kept..].to_vec();
        board.body.latest.clone_from(&new);
        board.body.drawn = Some(drawn[..kept].iter().copied().chain(new).collect());
        Ok(())
    }
}

pub fn people(users: &[u64]) -> String {
    users
        .iter()
        .map(|user| format!("<@{user}>"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Board for Giveaway {
    const KIND: Kind = Kind::Giveaway;
    const FEATURE: Feature = Feature::Community;

    fn press(
        board: &mut Activity<Self>,
        by: &Presser,
        action: &str,
        _: &[String],
    ) -> Result<(), Said> {
        eligible(board.body.role, by)?;
        if action != "join" {
            return Err(NO_SUCH);
        }
        if board.choices.remove(&by.user).is_none() {
            board.choices.insert(by.user, BTreeSet::from([0]));
        }
        Ok(())
    }

    fn told(board: &Activity<Self>, user: u64) -> Option<Said> {
        Some(if board.choices.contains_key(&user) {
            (
                "Bạn đã tham gia. Bấm lần nữa để rút.",
                "You are in. Press again to withdraw.",
            )
        } else {
            (
                "Bạn đã rút. Bấm lần nữa để tham gia lại.",
                "You are out. Press again to join.",
            )
        })
    }

    fn drawn(board: &Activity<Self>) -> Vec<u64> {
        board.body.latest.clone()
    }

    fn replace(board: &mut Activity<Self>, absent: &[u64]) {
        let body = &mut board.body;
        let Some(drawn) = &mut body.drawn else {
            return;
        };
        let before = drawn.len();
        drawn.retain(|user| !absent.contains(user));
        body.replaced.extend(absent);
        let left: Vec<u64> = board
            .choices
            .keys()
            .copied()
            .filter(|user| !drawn.contains(user) && !body.replaced.contains(user))
            .collect();
        let count = (before - drawn.len()).min(left.len());
        let new = lottery::draw(&mut rand::rng(), &left, count).unwrap_or_default();
        body.latest.retain(|user| !absent.contains(user));
        body.latest.extend(&new);
        drawn.extend(new);
        while drawn.len() < before
            && let Some(user) = body.displaced.pop()
        {
            body.replaced.retain(|other| *other != user);
            drawn.push(user);
        }
    }

    fn finish(board: &mut Activity<Self>) {
        if board.body.drawn.is_none() {
            let entries: Vec<u64> = board.choices.keys().copied().collect();
            let count = board.body.winners.min(entries.len());
            let drawn = lottery::draw(&mut rand::rng(), &entries, count).unwrap_or_default();
            board.body.latest.clone_from(&drawn);
            board.body.drawn = Some(drawn);
        }
    }

    fn render(board: &Activity<Self>, locale: Locale) -> Reply {
        let body = &board.body;
        let mut text = format!(
            "{} **{}**",
            locale.pick("Số giải:", "Winners:"),
            body.winners
        );
        text.push_str(&only(body.role, locale));
        text.push_str(&ends(board, locale));
        if let Some(drawn) = &body.drawn {
            text.push_str(&if drawn.is_empty() {
                locale
                    .pick("\nKhông có ai tham gia.", "\nNobody took part.")
                    .to_owned()
            } else {
                format!("\n🏆 {}", people(drawn))
            });
        }
        let embed = CreateEmbed::new()
            .title(crate::call::shorten(&format!("🎁 {}", body.prize), 256))
            .description(text)
            .footer(footer(board.id, board.choices.len(), locale));
        let mut reply = Reply::embed(embed);
        if board.open && body.drawn.is_none() {
            reply.rows = rows(vec![button(
                Self::KIND,
                board.id,
                "join",
                locale.pick("Tham gia / Rút", "Join / Leave"),
                ButtonStyle::Success,
            )]);
        }
        reply
    }

    fn announce(board: &Activity<Self>, locale: Locale) -> Option<Reply> {
        let drawn = board
            .body
            .drawn
            .as_ref()
            .filter(|drawn| !drawn.is_empty())?;
        let mut reply = Reply::text(format!(
            "🎉 {} {}: **{}**",
            locale.pick("Chúc mừng", "Congratulations,"),
            people(drawn),
            crate::call::shorten(&board.body.prize, 200)
        ));
        reply.mentions = drawn.iter().map(|user| UserId::new(*user)).collect();
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{board, person};
    use super::*;

    fn poll(multiple: bool) -> Activity<Poll> {
        board(Poll {
            question: "?".into(),
            options: vec!["a".into(), "b".into()],
            multiple,
            role: None,
        })
    }

    #[test]
    fn poll_choices_replace_add_and_go_back() {
        let mut single = poll(false);
        for (option, votes) in [("0", [1, 0]), ("1", [0, 1]), ("1", [0, 0])] {
            Poll::press(&mut single, &person(1), option, &[]).unwrap();
            assert_eq!(ballot::tally(&single.choices, 2), votes);
        }
        let mut several = poll(true);
        for option in ["0", "1"] {
            Poll::press(&mut several, &person(1), option, &[]).unwrap();
        }
        assert_eq!(ballot::tally(&several.choices, 2), [1, 1]);
        for wrong in ["2", "255", "256", "x", ""] {
            assert_eq!(
                Poll::press(&mut several, &person(1), wrong, &[]),
                Err(NO_SUCH)
            );
        }
    }

    #[test]
    fn only_the_role_takes_part() {
        let mut poll = poll(false);
        poll.body.role = Some(7);
        assert!(Poll::press(&mut poll, &person(1), "0", &[]).is_err() && poll.choices.is_empty());
        let member = Presser {
            roles: BTreeSet::from([7]),
            ..person(1)
        };
        assert!(Poll::press(&mut poll, &member, "0", &[]).is_ok());
    }

    fn giveaway(people: u64, winners: usize) -> Activity<Giveaway> {
        let mut giveaway = board(Giveaway {
            prize: "x".into(),
            winners,
            role: None,
            drawn: None,
            replaced: Vec::new(),
            latest: Vec::new(),
            displaced: Vec::new(),
        });
        for user in 1..=people {
            Giveaway::press(&mut giveaway, &person(user), "join", &[]).unwrap();
        }
        giveaway
    }

    #[test]
    fn winners_are_drawn_once() {
        let mut giveaway = giveaway(20, 3);
        Giveaway::finish(&mut giveaway);
        let drawn = giveaway.body.drawn.clone().unwrap();
        assert_eq!(drawn.iter().collect::<BTreeSet<_>>().len(), 3);
        // A crash before closing runs this again.
        Giveaway::finish(&mut giveaway);
        assert_eq!(giveaway.body.drawn, Some(drawn));
    }

    #[test]
    fn a_giveaway_may_have_fewer_people_than_prizes() {
        for people in [0, 2] {
            let mut giveaway = giveaway(people, 5);
            Giveaway::finish(&mut giveaway);
            assert_eq!(giveaway.body.drawn.as_ref().unwrap().len() as u64, people);
            assert_eq!(
                Giveaway::announce(&giveaway, Locale::Vi).is_some(),
                people > 0
            );
        }
    }

    #[test]
    fn rerolls_never_bring_somebody_back() {
        let mut giveaway = giveaway(5, 1);
        let host = person(100);
        assert!(Giveaway::reroll(&mut giveaway, &host, 1).is_err());
        Giveaway::finish(&mut giveaway);
        assert_eq!(
            Giveaway::reroll(&mut giveaway, &person(1), 1),
            Err(NOT_YOURS)
        );
        let mut seen = BTreeSet::from([giveaway.body.drawn.clone().unwrap()[0]]);
        for _ in 0..4 {
            Giveaway::reroll(&mut giveaway, &host, 1).unwrap();
            assert!(seen.insert(giveaway.body.drawn.clone().unwrap()[0]));
        }
        assert!(Giveaway::reroll(&mut giveaway, &host, 1).is_err());
        assert_eq!(giveaway.body.drawn.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn a_reroll_only_names_and_checks_the_new_people() {
        let mut giveaway = giveaway(4, 3);
        Giveaway::finish(&mut giveaway);
        let first = giveaway.body.drawn.clone().unwrap();
        assert_eq!(Giveaway::drawn(&giveaway), first);
        // Three are asked for, but only one more took part.
        Giveaway::reroll(&mut giveaway, &person(100), 3).unwrap();
        let new = Giveaway::drawn(&giveaway);
        assert_eq!(new.len(), 1);
        assert!(!first.contains(&new[0]));
        // That one has left, and nobody else remains.
        Giveaway::replace(&mut giveaway, &new);
        assert!(Giveaway::drawn(&giveaway).is_empty());
        assert_eq!(giveaway.body.drawn, Some(first));
    }

    #[test]
    fn a_decided_suggestion_takes_no_votes() {
        let mut suggestion = board(Suggestion {
            text: "x".into(),
            status: Status::Open,
            feedback: String::new(),
        });
        Suggestion::press(&mut suggestion, &person(1), "0", &[]).unwrap();
        suggestion.body.status = Status::from_name("done").unwrap();
        assert!(Suggestion::press(&mut suggestion, &person(2), "0", &[]).is_err());
        assert!(
            Suggestion::render(&suggestion, Locale::Vi).rows.is_empty()
                && Status::from_name("x").is_none()
        );
    }

    #[test]
    fn whoever_left_does_not_win() {
        let mut board = board(Giveaway {
            prize: "x".into(),
            winners: 2,
            role: None,
            drawn: None,
            replaced: Vec::new(),
            latest: Vec::new(),
            displaced: Vec::new(),
        });
        for user in 1..=4 {
            board.choices.insert(user, BTreeSet::from([0]));
        }
        Giveaway::finish(&mut board);
        let gone = Giveaway::drawn(&board)[0];
        Giveaway::replace(&mut board, &[gone]);
        let drawn = Giveaway::drawn(&board);
        assert!(drawn.len() == 2 && !drawn.contains(&gone));
        for _ in 0..2 {
            let absent = Giveaway::drawn(&board);
            Giveaway::replace(&mut board, &absent);
        }
        assert!(Giveaway::drawn(&board).is_empty());
    }
}
