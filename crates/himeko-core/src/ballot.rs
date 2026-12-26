//! Counting polls and votes. Counting only: nothing is ever enacted.

use std::collections::{BTreeMap, BTreeSet};

/// Votes by voter, so that voting again replaces the earlier vote.
pub type Ballots = BTreeMap<u64, BTreeSet<u8>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("that option does not exist")]
    UnknownOption,
    #[error("only one option can be chosen")]
    OneOnly,
}

/// Records a choice. An empty one takes the vote back.
pub fn cast(
    ballots: &mut Ballots,
    voter: u64,
    choice: BTreeSet<u8>,
    options: u8,
    multiple: bool,
) -> Result<(), Refused> {
    if choice.iter().any(|option| *option >= options) {
        return Err(Refused::UnknownOption);
    }
    if !multiple && choice.len() > 1 {
        return Err(Refused::OneOnly);
    }
    if choice.is_empty() {
        ballots.remove(&voter);
    } else {
        ballots.insert(voter, choice);
    }
    Ok(())
}

/// Votes for each option.
pub fn tally(ballots: &Ballots, options: u8) -> Vec<usize> {
    (0..options)
        .map(|option| {
            ballots
                .values()
                .filter(|choice| choice.contains(&option))
                .count()
        })
        .collect()
}

pub const YES: u8 = 0;
pub const NO: u8 = 1;
pub const ABSTAIN: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// Voters needed, those who abstain included.
    pub quorum: usize,
    /// Yes votes needed, in percent of yes and no together.
    pub approval: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Approved,
    Rejected,
    NoQuorum,
}

pub fn decide(ballots: &Ballots, rules: Rules) -> Outcome {
    if ballots.is_empty() || ballots.len() < rules.quorum {
        return Outcome::NoQuorum;
    }
    let count = tally(ballots, 3);
    let (yes, no) = (count[usize::from(YES)], count[usize::from(NO)]);
    // Whole numbers: 2 of 3 is not 67 percent.
    if yes > 0 && yes * 100 >= (yes + no) * usize::from(rules.approval) {
        Outcome::Approved
    } else {
        Outcome::Rejected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn votes(yes: u64, no: u64, abstain: u64) -> Ballots {
        let kinds = [(yes, YES), (no, NO), (abstain, ABSTAIN)];
        let choices = kinds
            .into_iter()
            .flat_map(|(count, choice)| (0..count).map(move |_| choice));
        (0..)
            .zip(choices)
            .map(|(voter, choice)| (voter, BTreeSet::from([choice])))
            .collect()
    }

    #[test]
    fn voting_again_replaces_and_an_empty_choice_withdraws() {
        let mut ballots = Ballots::new();
        cast(&mut ballots, 1, BTreeSet::from([0]), 3, false).unwrap();
        cast(&mut ballots, 1, BTreeSet::from([2]), 3, false).unwrap();
        assert_eq!(tally(&ballots, 3), [0, 0, 1]);
        assert_eq!(
            cast(&mut ballots, 1, BTreeSet::from([0, 1]), 3, false),
            Err(Refused::OneOnly)
        );
        assert_eq!(
            cast(&mut ballots, 1, BTreeSet::from([3]), 3, true),
            Err(Refused::UnknownOption)
        );
        assert_eq!(tally(&ballots, 3), [0, 0, 1]);
        cast(&mut ballots, 1, BTreeSet::new(), 3, false).unwrap();
        assert!(ballots.is_empty());
    }

    #[test]
    fn thresholds_are_exact() {
        let rules = |quorum, approval| Rules { quorum, approval };
        assert_eq!(decide(&votes(2, 1, 0), rules(1, 67)), Outcome::Rejected);
        assert_eq!(decide(&votes(2, 1, 0), rules(1, 66)), Outcome::Approved);
        assert_eq!(decide(&votes(1, 1, 0), rules(1, 50)), Outcome::Approved);
        assert_eq!(decide(&votes(1, 1, 0), rules(1, 51)), Outcome::Rejected);
    }

    #[test]
    fn abstaining_counts_for_the_quorum_only() {
        let rules = Rules {
            quorum: 5,
            approval: 60,
        };
        assert_eq!(decide(&votes(2, 1, 1), rules), Outcome::NoQuorum);
        assert_eq!(decide(&votes(2, 1, 2), rules), Outcome::Approved);
        assert_eq!(decide(&votes(0, 0, 5), rules), Outcome::Rejected);
        assert_eq!(
            decide(
                &Ballots::new(),
                Rules {
                    quorum: 0,
                    approval: 0
                }
            ),
            Outcome::NoQuorum
        );
    }
}
