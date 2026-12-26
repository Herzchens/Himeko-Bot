//! Choosing maps: at random, or by bans and picks for a series.

use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::lottery::{self, Refused};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Series {
    Bo1,
    Bo3,
    Bo5,
}

impl Series {
    pub const fn maps(self) -> usize {
        match self {
            Self::Bo1 => 1,
            Self::Bo3 => 3,
            Self::Bo5 => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Ban,
    Pick,
}

/// Maps for a series, all different.
pub fn random(
    rng: &mut impl Rng,
    pool: &[String],
    excluded: &[String],
    series: Series,
) -> Result<Vec<String>, Refused> {
    let left: Vec<String> = pool
        .iter()
        .filter(|map| !excluded.iter().any(|no| no.eq_ignore_ascii_case(map)))
        .cloned()
        .collect();
    lottery::draw(rng, &left, series.maps())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VetoError {
    #[error("the pool needs at least {0} different maps")]
    SmallPool(usize),
    #[error("it is the other team's turn")]
    NotYourTurn,
    #[error("that map is not left")]
    NotLeft,
    #[error("the maps are decided")]
    Finished,
}

/// Two teams take turns. The last map left decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Veto {
    left: Vec<String>,
    steps: Vec<Action>,
    pub done: Vec<(usize, Action, String)>,
}

impl Veto {
    pub fn new(pool: &[String], series: Series) -> Result<Self, VetoError> {
        let mut left = Vec::<String>::new();
        for map in pool {
            if !left.iter().any(|known| known.eq_ignore_ascii_case(map)) {
                left.push(map.clone());
            }
        }
        let maps = series.maps();
        if left.len() < maps {
            return Err(VetoError::SmallPool(maps));
        }
        // Two bans, the picks, then bans until the decider is left.
        let bans = left.len() - maps;
        let early = if series == Series::Bo1 {
            bans
        } else {
            bans.min(2)
        };
        let mut steps = vec![Action::Ban; early];
        steps.extend(vec![Action::Pick; maps - 1]);
        steps.extend(vec![Action::Ban; bans - early]);
        Ok(Self {
            left,
            steps,
            done: Vec::new(),
        })
    }

    pub fn left(&self) -> &[String] {
        &self.left
    }

    /// The team to move and what it does.
    pub fn turn(&self) -> Option<(usize, Action)> {
        self.steps
            .get(self.done.len())
            .map(|action| (self.done.len() % 2, *action))
    }

    pub fn act(&mut self, team: usize, map: &str) -> Result<(), VetoError> {
        let (turn, action) = self.turn().ok_or(VetoError::Finished)?;
        if turn != team {
            return Err(VetoError::NotYourTurn);
        }
        let at = self
            .left
            .iter()
            .position(|known| known.eq_ignore_ascii_case(map))
            .ok_or(VetoError::NotLeft)?;
        let map = self.left.remove(at);
        self.done.push((team, action, map));
        Ok(())
    }

    /// The maps in playing order, once all are decided.
    pub fn result(&self) -> Option<Vec<&str>> {
        if self.turn().is_some() {
            return None;
        }
        let picked = self
            .done
            .iter()
            .filter(|(_, action, _)| *action == Action::Pick)
            .map(|(_, _, map)| map);
        Some(
            picked
                .chain(self.left.first())
                .map(String::as_str)
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::*;

    fn pool(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("Map{i}")).collect()
    }

    #[test]
    fn a_series_has_different_maps_and_respects_exclusions() {
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..50 {
            let maps = random(&mut rng, &pool(4), &["map0".into()], Series::Bo3).unwrap();
            assert!(maps.len() == 3 && !maps.contains(&"Map0".to_owned()));
        }
        assert_eq!(
            random(&mut rng, &pool(3), &["Map1".into()], Series::Bo3),
            Err(Refused::TooMany(2))
        );
    }

    #[test]
    fn every_series_ends_with_the_right_number_of_maps() {
        for series in [Series::Bo1, Series::Bo3, Series::Bo5] {
            for size in series.maps()..=12 {
                let mut veto = Veto::new(&pool(size), series).unwrap();
                while let Some((team, _)) = veto.turn() {
                    let map = veto.left()[0].clone();
                    veto.act(team, &map).unwrap();
                }
                assert_eq!(
                    veto.result().unwrap().len(),
                    series.maps(),
                    "{series:?} {size}"
                );
            }
        }
    }

    #[test]
    fn a_best_of_three_follows_the_usual_order() {
        use Action::{Ban, Pick};
        let mut veto = Veto::new(&pool(7), Series::Bo3).unwrap();
        let mut order = Vec::new();
        while let Some((team, action)) = veto.turn() {
            order.push((team, action));
            let map = veto.left()[0].clone();
            veto.act(team, &map).unwrap();
        }
        assert_eq!(
            order,
            [(0, Ban), (1, Ban), (0, Pick), (1, Pick), (0, Ban), (1, Ban)]
        );
        assert_eq!(veto.result().unwrap(), ["Map2", "Map3", "Map6"]);
        assert_eq!(veto.act(0, "Map6"), Err(VetoError::Finished));
    }

    #[test]
    fn turns_and_taken_maps_are_refused_without_a_change() {
        let mut veto = Veto::new(&pool(5), Series::Bo1).unwrap();
        assert_eq!(veto.act(1, "Map1"), Err(VetoError::NotYourTurn));
        veto.act(0, "map1").unwrap();
        let before = veto.clone();
        assert_eq!(veto.act(1, "Map1"), Err(VetoError::NotLeft));
        assert_eq!(veto, before);
        assert_eq!(
            Veto::new(&["A".into(), "a".into()], Series::Bo3),
            Err(VetoError::SmallPool(3))
        );
    }
}
