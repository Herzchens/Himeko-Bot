//! How Himeko feels about one person.
//!
//! The model only suggests what a message did to her, in a mark below its
//! answer. The numbers, their limits and how they fade are decided here. None
//! of it ever changes what somebody may do.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feeling {
    Happy,
    Amused,
    Affectionate,
    Curious,
    Surprised,
    Sad,
    Worried,
    Annoyed,
    Angry,
    Hurt,
    Sulky,
    Embarrassed,
}

impl Feeling {
    pub const ALL: [Self; 12] = [
        Self::Happy,
        Self::Amused,
        Self::Affectionate,
        Self::Curious,
        Self::Surprised,
        Self::Sad,
        Self::Worried,
        Self::Annoyed,
        Self::Angry,
        Self::Hurt,
        Self::Sulky,
        Self::Embarrassed,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Happy => "happy",
            Self::Amused => "amused",
            Self::Affectionate => "affectionate",
            Self::Curious => "curious",
            Self::Surprised => "surprised",
            Self::Sad => "sad",
            Self::Worried => "worried",
            Self::Annoyed => "annoyed",
            Self::Angry => "angry",
            Self::Hurt => "hurt",
            Self::Sulky => "sulky",
            Self::Embarrassed => "embarrassed",
        }
    }
}

/// What somebody did. Only this is remembered, never their words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Teased,
    Insulted,
    Apologized,
    Thanked,
}

impl Event {
    const fn in_words(self) -> &'static str {
        match self {
            Self::Teased => "teased you",
            Self::Insulted => "insulted you",
            Self::Apologized => "said sorry",
            Self::Thanked => "thanked you",
        }
    }
}

/// What the model suggests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    pub feeling: Option<(Feeling, i16)>,
    pub event: Option<Event>,
}

impl Mark {
    /// Without what the message itself disproves. Models mix up who said sorry,
    /// and write that an insult made them less annoyed.
    #[must_use]
    pub fn checked(mut self, message: &str) -> Self {
        let words = crate::search::fold(message);
        let says_sorry = ["loi", "sorry", "apolog", "my bad", "tha thu", "tha cho"]
            .iter()
            .any(|word| words.contains(word));
        if self.event == Some(Event::Apologized) && !says_sorry {
            self.event = None;
        }
        if self.event == Some(Event::Insulted) {
            self.feeling = self.feeling.map(|(feeling, change)| match feeling {
                Feeling::Happy | Feeling::Amused | Feeling::Affectionate | Feeling::Curious => {
                    (feeling, -change.abs())
                }
                _ => (feeling, change.abs()),
            });
        }
        self
    }
}

const MARK: &str = "[mood";

fn parse(inside: &str) -> Option<Mark> {
    let mut mark = Mark::default();
    let mut feeling = None;
    let mut change = None;
    for word in inside
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '-')
        .filter(|word| !word.is_empty())
    {
        let word = word.to_ascii_lowercase();
        if let Ok(number) = word.parse::<i16>() {
            change = Some(number.clamp(-3, 3));
        } else if let Some(known) = Feeling::ALL.into_iter().find(|known| known.id() == word) {
            feeling = Some(known);
        } else {
            mark.event = match word.as_str() {
                "teased" => Some(Event::Teased),
                "insulted" => Some(Event::Insulted),
                "apologized" | "sorry" => Some(Event::Apologized),
                "thanked" => Some(Event::Thanked),
                _ => mark.event,
            };
        }
    }
    mark.feeling = feeling.map(|feeling| (feeling, change.unwrap_or(1)));
    (mark != Mark::default()).then_some(mark)
}

/// Takes the mark out of an answer, whether it can be read or not. Nobody is
/// ever to see one.
pub fn take_mark(text: &mut String) -> Option<Mark> {
    let mut found = None;
    let mut cut = false;
    // Models also write it in other brackets.
    let first = |text: &str| {
        let text = text.to_ascii_lowercase();
        ["[", "<", "(", "{"]
            .iter()
            .filter_map(|open| text.find(&MARK.replace('[', open)))
            .min()
    };
    while let Some(start) = first(text) {
        let line = text[start..].find('\n').unwrap_or(text.len() - start);
        let (inside, end) = match text[start..start + line].find([']', '>', ')', '}']) {
            Some(end) => (&text[start + MARK.len()..start + end], end + 1),
            None => (&text[start + MARK.len()..start + line], line),
        };
        found = parse(inside).or(found);
        let before = text[..start].trim_end_matches(['`', '*', ' ']).len();
        let after = text[start + end..]
            .trim_start_matches(['`', '*'])
            .to_owned();
        text.truncate(before);
        text.push_str(&after);
        cut = true;
    }
    if cut {
        text.truncate(text.trim_end().len());
    }
    found
}

/// How she treats somebody because of what they did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Manner {
    Normal,
    Reserved,
    Dismissive,
    /// Does not talk for a few minutes.
    Disengaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Closeness {
    Stranger,
    Acquaintance,
    Familiar,
    Friend,
    CloseFriend,
    Confidant,
}

impl Closeness {
    pub const fn in_words(self) -> &'static str {
        match self {
            Self::Stranger => "a stranger",
            Self::Acquaintance => "an acquaintance",
            Self::Familiar => "somebody you know well",
            Self::Friend => "a friend",
            Self::CloseFriend => "a close friend",
            Self::Confidant => "somebody you trust with everything",
        }
    }
}

const RESERVED: u8 = 25;
const DISMISSIVE: u8 = 50;
const ENOUGH: u8 = 75;
/// Seconds in which she does not want to talk.
pub const PAUSE: (i64, i64) = (300, 600);
const FEELINGS: usize = 4;
const EVENTS: usize = 6;
/// Days for which she remembers what somebody did.
const REMEMBERED: i64 = 30;
/// Familiarity somebody can gain in one day, so that writing a lot is no way.
const A_DAY: u8 = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relation {
    /// Until when everything below has faded.
    at: i64,
    /// From 1 to 100.
    feelings: BTreeMap<Feeling, u8>,
    dissatisfaction: u8,
    /// She has said that it is too much.
    warned: bool,
    /// Until when she does not talk.
    until: i64,
    familiarity: u16,
    /// The day of the last exchange and what it has brought so far.
    day: i64,
    gained: u8,
    events: Vec<(Event, i64)>,
}

impl Relation {
    /// As it is now: everything fades by one point a minute.
    #[must_use]
    pub fn settled(mut self, now: i64) -> Self {
        // A clock that was set back must neither freeze nor lengthen anything.
        self.at = self.at.min(now);
        self.until = self.until.min(now + PAUSE.1);
        let minutes = (now - self.at) / 60;
        let faded = u8::try_from(minutes).unwrap_or(u8::MAX);
        self.at += minutes * 60;
        self.dissatisfaction = self.dissatisfaction.min(100).saturating_sub(faded);
        self.feelings.retain(|_, strength| {
            *strength = (*strength).min(100).saturating_sub(faded);
            *strength > 0
        });
        if self.dissatisfaction < RESERVED {
            self.warned = false;
        }
        self.events.retain(|(_, at)| now - at < REMEMBERED * 86_400);
        self
    }

    pub const fn manner(&self, now: i64) -> Manner {
        if self.until > now {
            Manner::Disengaged
        } else if self.dissatisfaction >= DISMISSIVE {
            Manner::Dismissive
        } else if self.dissatisfaction >= RESERVED {
            Manner::Reserved
        } else {
            Manner::Normal
        }
    }

    pub const fn closeness(&self) -> Closeness {
        match self.familiarity {
            0..15 => Closeness::Stranger,
            15..60 => Closeness::Acquaintance,
            60..150 => Closeness::Familiar,
            150..350 => Closeness::Friend,
            350..700 => Closeness::CloseFriend,
            _ => Closeness::Confidant,
        }
    }

    /// After she answered somebody. Returns whether this answer was the one in
    /// which they had to be warned.
    pub fn answered(&mut self, mark: Option<Mark>, now: i64) -> bool {
        *self = std::mem::take(self).settled(now);
        let mark = mark.unwrap_or_default();
        let was_warned = self.warned;
        let warns = self.manner(now) == Manner::Dismissive && !was_warned;
        self.warned |= warns;
        let insulted = mark.event == Some(Event::Insulted);
        if let Some((feeling, change)) = mark.feeling {
            self.feel(feeling, change);
        }
        if insulted {
            self.dissatisfaction = self.dissatisfaction.saturating_add(25).min(100);
            if self.dissatisfaction >= ENOUGH && was_warned {
                let longer = i64::from(self.dissatisfaction - ENOUGH) * 12;
                self.until = now + (PAUSE.0 + longer).min(PAUSE.1);
                self.warned = false;
                // Afterwards she is still cool, but ready to talk.
                self.dissatisfaction = DISMISSIVE + 10;
            }
        } else {
            let less = match mark.event {
                Some(Event::Apologized) => 20,
                Some(Event::Thanked) => 10,
                _ => 5,
            };
            self.dissatisfaction = self.dissatisfaction.saturating_sub(less);
        }
        if let Some(event) = mark.event {
            self.events.push((event, now));
            if self.events.len() > EVENTS {
                self.events.remove(0);
            }
        }
        self.meet(insulted, now / 86_400);
        warns
    }

    fn feel(&mut self, feeling: Feeling, change: i16) {
        let strength = i16::from(self.feelings.get(&feeling).copied().unwrap_or(0));
        let strength = (strength + change.clamp(-3, 3) * 15).clamp(0, 100);
        self.feelings.remove(&feeling);
        if let Some(strength) = u8::try_from(strength).ok().filter(|strength| *strength > 0) {
            self.feelings.insert(feeling, strength);
        }
        while self.feelings.len() > FEELINGS {
            let weakest = self
                .feelings
                .iter()
                .filter(|(known, _)| **known != feeling)
                .min_by_key(|(_, strength)| **strength)
                .map(|(known, _)| *known);
            let Some(weakest) = weakest else { break };
            self.feelings.remove(&weakest);
        }
    }

    fn meet(&mut self, insulted: bool, day: i64) {
        if insulted {
            self.familiarity = self.familiarity.saturating_sub(2);
            return;
        }
        let points = if self.day == day { 1 } else { 3 };
        if self.day != day {
            self.day = day;
            self.gained = 0;
        }
        let points = points.min(A_DAY.saturating_sub(self.gained));
        self.gained += points;
        self.familiarity = self.familiarity.saturating_add(points.into());
    }

    /// What the model is told.
    pub fn in_words(&self, now: i64) -> String {
        let mut text = String::new();
        if !self.feelings.is_empty() {
            let feelings: Vec<String> = self
                .feelings
                .iter()
                .map(|(feeling, strength)| {
                    let strength = match strength {
                        0..20 => "a trace",
                        20..40 => "mild",
                        40..60 => "clear",
                        60..80 => "strong",
                        _ => "very strong",
                    };
                    format!("{} ({strength})", feeling.id())
                })
                .collect();
            text.push_str(&format!(
                "What you feel toward them: {}\n",
                feelings.join(", ")
            ));
        }
        if !self.events.is_empty() {
            let events: Vec<String> = self
                .events
                .iter()
                .map(|(event, at)| {
                    let ago = (now - at).max(0);
                    let when = match ago {
                        0..3600 => "within the hour".to_owned(),
                        3600..86_400 => format!("{} h ago", ago / 3600),
                        _ => format!("{} days ago", ago / 86_400),
                    };
                    format!("{} ({when})", event.in_words())
                })
                .collect();
            text.push_str(&format!("What they did before: {}\n", events.join(", ")));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const INSULT: Mark = Mark {
        feeling: Some((Feeling::Annoyed, 3)),
        event: Some(Event::Insulted),
    };

    #[test]
    fn marks_are_read_and_never_shown() {
        for (said, left, feeling, event) in [
            (
                "Ừ.\n[mood: amused +1, teased]",
                "Ừ.",
                Some((Feeling::Amused, 1)),
                Some(Event::Teased),
            ),
            (
                "Thôi nhé.\n`[Mood: angry +99, insulted]`",
                "Thôi nhé.",
                Some((Feeling::Angry, 3)),
                Some(Event::Insulted),
            ),
            (
                "Hết giận rồi.\n[mood: annoyed -2",
                "Hết giận rồi.",
                Some((Feeling::Annoyed, -2)),
                None,
            ),
            (
                "Vui [mood: happy] ghê\n[mood: curious +2]",
                "Vui ghê",
                Some((Feeling::Curious, 2)),
                None,
            ),
        ] {
            let mut text = said.to_owned();
            let mark = take_mark(&mut text).unwrap();
            assert_eq!(
                (text.as_str(), mark.feeling, mark.event),
                (left, feeling, event),
                "{said}"
            );
        }
        let mut odd = "Ừ.\n[mood: ???]".to_owned();
        assert_eq!(take_mark(&mut odd), None);
        let mut other = "Python 3.15 nhé.\n\n<mood: none>".to_owned();
        assert_eq!(take_mark(&mut other), None);
        assert_eq!(other, "Python 3.15 nhé.");
        assert_eq!(odd, "Ừ.");
        let mut unchanged = "Ừ.\n[mood: none]".to_owned();
        assert_eq!(take_mark(&mut unchanged), None);
        assert_eq!(unchanged, "Ừ.");
        let mut none = "Ừ. [mô tả]".to_owned();
        assert_eq!(take_mark(&mut none), None);
        assert_eq!(none, "Ừ. [mô tả]");
    }

    #[test]
    fn marks_that_cannot_be_true_are_corrected() {
        let sorry = Mark {
            feeling: None,
            event: Some(Event::Apologized),
        };
        assert_eq!(sorry.checked("7 nhân 8 là 56 chứ").event, None);
        assert_eq!(sorry.checked("Xin lỗi nhé"), sorry);
        let odd = Mark {
            feeling: Some((Feeling::Annoyed, -2)),
            event: Some(Event::Insulted),
        };
        assert_eq!(odd.checked("").feeling, Some((Feeling::Annoyed, 2)));
    }

    #[test]
    fn a_pause_needs_a_warning_and_ends() {
        let mut relation = Relation::default();
        let mut warnings = 0;
        let mut insults = 0;
        while relation.manner(1000) != Manner::Disengaged {
            warnings += usize::from(relation.answered(Some(INSULT), 1000));
            insults += 1;
            assert!(insults < 10);
        }
        assert_eq!((warnings, insults), (1, 4));
        assert!((1000 + PAUSE.0..=1000 + PAUSE.1).contains(&relation.until));
        let later = relation.clone().settled(1000 + PAUSE.1);
        assert_ne!(later.manner(1000 + PAUSE.1), Manner::Disengaged);
        assert_eq!(
            later.settled(1000 + 3600).manner(1000 + 3600),
            Manner::Normal
        );
        // Afterwards it takes another warning.
        let mut again = relation.settled(1700);
        let mut warnings = 0;
        while again.manner(1700) != Manner::Disengaged {
            warnings += usize::from(again.answered(Some(INSULT), 1700));
        }
        assert_eq!(warnings, 1);
    }

    #[test]
    fn only_insults_make_her_cool_and_kindness_helps() {
        let mut relation = Relation::default();
        for _ in 0..50 {
            relation.answered(
                Some(Mark {
                    feeling: Some((Feeling::Angry, 3)),
                    event: Some(Event::Teased),
                }),
                1000,
            );
        }
        assert_eq!(relation.manner(1000), Manner::Normal);
        relation.answered(Some(INSULT), 1000);
        relation.answered(Some(INSULT), 1000);
        assert_eq!(relation.manner(1000), Manner::Dismissive);
        let sorry = Mark {
            feeling: None,
            event: Some(Event::Apologized),
        };
        relation.answered(Some(sorry), 1000);
        assert_eq!(relation.manner(1000), Manner::Reserved);
        relation.answered(None, 1000);
        relation.answered(None, 1000);
        assert_eq!(relation.manner(1000), Manner::Normal);
    }

    #[test]
    fn feelings_fade_and_stay_few() {
        let mut relation = Relation::default();
        for feeling in Feeling::ALL {
            relation.answered(
                Some(Mark {
                    feeling: Some((feeling, 2)),
                    event: None,
                }),
                1000,
            );
        }
        assert_eq!(relation.feelings.len(), FEELINGS);
        // Looking often must not keep anything from fading.
        let mut often = relation.clone();
        for second in 0..1800 {
            often = often.settled(1000 + second);
        }
        assert_eq!(often.settled(2800), relation.clone().settled(2800));
        assert!(relation.settled(1000 + 3600).feelings.is_empty());
    }

    #[test]
    fn closeness_takes_days_and_not_messages() {
        let mut spammer = Relation::default();
        for _ in 0..1000 {
            spammer.answered(None, DAY);
        }
        assert_eq!(spammer.closeness(), Closeness::Stranger);
        let mut friend = Relation::default();
        for day in 1..=60 {
            friend.answered(None, day * DAY);
        }
        assert_eq!(friend.closeness(), Closeness::Friend);
    }

    #[test]
    fn a_wrong_clock_or_odd_data_locks_nobody_out() {
        let odd: Relation = serde_json::from_str(
            r#"{"at": 99999999999, "until": 99999999999, "dissatisfaction": 255}"#,
        )
        .unwrap();
        let now = 1000;
        let settled = odd.settled(now);
        assert!(settled.until <= now + PAUSE.1);
        let later = settled.settled(now + PAUSE.1);
        assert_ne!(later.manner(now + PAUSE.1), Manner::Disengaged);
    }

    #[test]
    fn she_knows_what_happened_but_no_words() {
        let mut relation = Relation::default();
        relation.answered(Some(INSULT), 1000);
        let text = relation.settled(1000 + 2 * DAY).in_words(1000 + 2 * DAY);
        assert_eq!(text, "What they did before: insulted you (2 days ago)\n");
    }
}
