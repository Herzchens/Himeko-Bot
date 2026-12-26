//! Dividing players into teams under explicit wishes.

use rand::Rng;

use crate::lottery;

pub const MAX_PLAYERS: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wishes {
    /// Seats of each team.
    pub sizes: Vec<usize>,
    /// Player and the team they stay in.
    pub locked: Vec<(u64, usize)>,
    /// Pairs that must not meet in one team.
    pub apart: Vec<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Division {
    pub teams: Vec<Vec<u64>>,
    /// Players without a seat. Never dropped silently.
    pub reserve: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Impossible {
    #[error("at least two teams of one player are needed")]
    TooFewTeams,
    #[error("at most {MAX_PLAYERS} players can be divided")]
    TooManyPlayers,
    #[error("there are fewer players than teams")]
    TooFewPlayers,
    #[error("player {0} is locked but does not take part")]
    UnknownPlayer(u64),
    #[error("team {0} does not exist")]
    UnknownTeam(usize),
    #[error("player {0} is locked into two teams")]
    LockedTwice(u64),
    #[error("more players are locked into team {0} than it has seats")]
    TeamFull(usize),
    #[error("players {0} and {1} cannot be kept apart")]
    LockedTogether(u64, u64),
    #[error("no division fulfils every wish")]
    Contradiction,
    #[error("no division was found in reasonable time")]
    TooHard,
}

/// Teams as even as possible.
pub fn even_sizes(players: usize, teams: usize) -> Vec<usize> {
    (0..teams)
        .map(|team| players / teams + usize::from(team < players % teams))
        .collect()
}

const MAX_STEPS: u32 = 50_000;

pub fn divide(
    rng: &mut impl Rng,
    players: &[u64],
    wishes: &Wishes,
) -> Result<Division, Impossible> {
    let mut players = players.to_vec();
    players.sort_unstable();
    players.dedup();
    let teams = wishes.sizes.len();
    if teams < 2 || wishes.sizes.contains(&0) {
        return Err(Impossible::TooFewTeams);
    }
    if players.len() > MAX_PLAYERS {
        return Err(Impossible::TooManyPlayers);
    }
    if players.len() < teams {
        return Err(Impossible::TooFewPlayers);
    }

    let mut seats: Vec<Vec<u64>> = vec![Vec::new(); teams];
    let mut locked = wishes.locked.clone();
    locked.sort_unstable();
    locked.dedup();
    for (player, team) in locked {
        if !players.contains(&player) {
            return Err(Impossible::UnknownPlayer(player));
        }
        if team >= teams {
            return Err(Impossible::UnknownTeam(team));
        }
        if seats.iter().any(|seated| seated.contains(&player)) {
            return Err(Impossible::LockedTwice(player));
        }
        if let Some(enemy) = seats[team]
            .iter()
            .find(|other| wishes.separates(player, **other))
        {
            return Err(Impossible::LockedTogether(*enemy, player));
        }
        if seats[team].len() == wishes.sizes[team] {
            return Err(Impossible::TeamFull(team));
        }
        seats[team].push(player);
    }

    let mut waiting: Vec<u64> = players
        .iter()
        .copied()
        .filter(|player| !seats.iter().any(|team| team.contains(player)))
        .collect();
    lottery::shuffle(rng, &mut waiting);
    let free: usize = wishes
        .sizes
        .iter()
        .sum::<usize>()
        .saturating_sub(players.len() - waiting.len());
    // Too few seats: chance decides who sits out, before anything else.
    let reserve = waiting.split_off(free.min(waiting.len()));
    // Those with most wishes first, while there is still room to choose.
    waiting.sort_by_key(|player| {
        std::cmp::Reverse(
            wishes
                .apart
                .iter()
                .filter(|(a, b)| a == player || b == player)
                .count(),
        )
    });

    let targets = targets(&wishes.sizes, &seats, waiting.len());
    let mut steps = 0;
    if !place(rng, &waiting, &targets, wishes, &mut seats, &mut steps) {
        return Err(if steps >= MAX_STEPS {
            Impossible::TooHard
        } else {
            Impossible::Contradiction
        });
    }
    for team in &mut seats {
        lottery::shuffle(rng, team);
    }
    Ok(Division {
        teams: seats,
        reserve,
    })
}

/// With fewer players than seats the gaps are spread evenly.
fn targets(sizes: &[usize], seats: &[Vec<u64>], mut waiting: usize) -> Vec<usize> {
    let mut filled: Vec<usize> = seats.iter().map(Vec::len).collect();
    while waiting > 0 {
        let Some(team) = (0..sizes.len())
            .filter(|t| filled[*t] < sizes[*t])
            .min_by_key(|t| filled[*t])
        else {
            break;
        };
        filled[team] += 1;
        waiting -= 1;
    }
    filled
}

fn place(
    rng: &mut impl Rng,
    waiting: &[u64],
    targets: &[usize],
    wishes: &Wishes,
    seats: &mut [Vec<u64>],
    steps: &mut u32,
) -> bool {
    let Some((player, rest)) = waiting.split_first() else {
        return true;
    };
    let mut order: Vec<usize> = (0..seats.len()).collect();
    lottery::shuffle(rng, &mut order);
    for team in order {
        *steps += 1;
        if *steps >= MAX_STEPS {
            return false;
        }
        if seats[team].len() >= targets[team]
            || seats[team]
                .iter()
                .any(|other| wishes.separates(*player, *other))
        {
            continue;
        }
        seats[team].push(*player);
        if place(rng, rest, targets, wishes, seats, steps) {
            return true;
        }
        seats[team].pop();
    }
    false
}

impl Wishes {
    fn separates(&self, a: u64, b: u64) -> bool {
        self.apart
            .iter()
            .any(|pair| *pair == (a, b) || *pair == (b, a))
    }
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::*;

    fn wishes(sizes: &[usize]) -> Wishes {
        Wishes {
            sizes: sizes.to_vec(),
            ..Wishes::default()
        }
    }

    fn all(division: &Division) -> Vec<u64> {
        let mut all: Vec<u64> = division
            .teams
            .iter()
            .flatten()
            .chain(&division.reserve)
            .copied()
            .collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn nobody_is_lost_when_there_are_too_many() {
        let mut rng = StdRng::seed_from_u64(1);
        let players: Vec<u64> = (1..=13).collect();
        let division = divide(&mut rng, &players, &wishes(&[5, 5])).unwrap();
        assert_eq!(
            division.teams.iter().map(Vec::len).collect::<Vec<_>>(),
            [5, 5]
        );
        assert_eq!(division.reserve.len(), 3);
        assert_eq!(all(&division), players);
    }

    #[test]
    fn missing_players_are_spread_and_duplicates_count_once() {
        let mut rng = StdRng::seed_from_u64(2);
        let division = divide(&mut rng, &[1, 1, 2, 3, 4, 5, 6, 7], &wishes(&[5, 5])).unwrap();
        let mut sizes: Vec<usize> = division.teams.iter().map(Vec::len).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [3, 4]);
        assert_eq!(all(&division), [1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn wishes_hold_every_time() {
        let mut rng = StdRng::seed_from_u64(3);
        let wishes = Wishes {
            sizes: vec![5, 5],
            locked: vec![(1, 1), (9, 0)],
            apart: vec![(2, 3), (1, 4), (5, 9)],
        };
        for _ in 0..200 {
            let division = divide(&mut rng, &(1..=10).collect::<Vec<_>>(), &wishes).unwrap();
            let team = |player| {
                division
                    .teams
                    .iter()
                    .position(|team| team.contains(&player))
                    .unwrap()
            };
            assert_eq!((team(1), team(9), team(4), team(5)), (1, 0, 0, 1));
            assert_ne!(team(2), team(3));
        }
    }

    #[test]
    fn contradictions_are_explained() {
        let mut rng = StdRng::seed_from_u64(4);
        let players = [1, 2, 3, 4];
        let mut check = |sizes: &[usize], locked: &[(u64, usize)], apart: &[(u64, u64)]| {
            let wishes = Wishes {
                sizes: sizes.to_vec(),
                locked: locked.to_vec(),
                apart: apart.to_vec(),
            };
            divide(&mut rng, &players, &wishes).unwrap_err()
        };
        assert_eq!(
            check(&[2, 2], &[], &[(1, 2), (2, 3), (1, 3)]),
            Impossible::Contradiction
        );
        assert_eq!(
            check(&[2, 2], &[(1, 0), (2, 0)], &[(2, 1)]),
            Impossible::LockedTogether(1, 2)
        );
        assert_eq!(
            check(&[1, 3], &[(1, 0), (2, 0)], &[]),
            Impossible::TeamFull(0)
        );
        assert_eq!(
            check(&[2, 2], &[(1, 0), (1, 1)], &[]),
            Impossible::LockedTwice(1)
        );
        assert_eq!(check(&[2, 2], &[(9, 0)], &[]), Impossible::UnknownPlayer(9));
        assert_eq!(check(&[2, 2], &[(1, 2)], &[]), Impossible::UnknownTeam(2));
        assert_eq!(check(&[4], &[], &[]), Impossible::TooFewTeams);
        assert_eq!(check(&[1; 5], &[], &[]), Impossible::TooFewPlayers);
    }

    #[test]
    fn a_hard_question_ends() {
        let mut rng = StdRng::seed_from_u64(5);
        let players: Vec<u64> = (1..=40).collect();
        // Everybody apart from everybody has no answer with four teams.
        let apart = players
            .iter()
            .flat_map(|a| players.iter().filter(move |b| a < b).map(move |b| (*a, *b)))
            .collect();
        let wishes = Wishes {
            sizes: vec![10; 4],
            locked: vec![],
            apart,
        };
        assert!(divide(&mut rng, &players, &wishes).is_err());
    }

    #[test]
    fn even_sizes_differ_by_at_most_one() {
        assert_eq!(even_sizes(10, 3), [4, 3, 3]);
        assert_eq!(even_sizes(4, 2), [2, 2]);
    }
}
