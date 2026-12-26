//! Every random choice: utilities, giveaways, teams and maps share it.

use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("there is nothing to choose from")]
    Empty,
    #[error("only {0} can be chosen")]
    TooMany(usize),
    #[error("the lower bound is above the upper bound")]
    Reversed,
    #[error("a weight has to be a positive number")]
    Weight,
}

/// A whole number in `low..=high`.
pub fn number(rng: &mut impl Rng, low: i64, high: i64) -> Result<i64, Refused> {
    if low > high {
        return Err(Refused::Reversed);
    }
    Ok(rng.random_range(low..=high))
}

/// `count` different items, in the order drawn. Repeated input stays one item.
pub fn draw<T: Clone + Ord>(
    rng: &mut impl Rng,
    items: &[T],
    count: usize,
) -> Result<Vec<T>, Refused> {
    let mut unique = items.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.is_empty() || count == 0 {
        return Err(Refused::Empty);
    }
    if count > unique.len() {
        return Err(Refused::TooMany(unique.len()));
    }
    let (chosen, _) = unique.partial_shuffle(rng, count);
    Ok(chosen.to_vec())
}

/// One item, with chances in proportion to whole weights.
pub fn weighted<'a, T>(rng: &mut impl Rng, items: &'a [(T, u32)]) -> Result<&'a T, Refused> {
    if items.is_empty() {
        return Err(Refused::Empty);
    }
    if items.iter().any(|(_, weight)| *weight == 0) {
        return Err(Refused::Weight);
    }
    items
        .choose_weighted(rng, |(_, weight)| *weight)
        .map(|(item, _)| item)
        .map_err(|_| Refused::Weight)
}

pub fn shuffle<T>(rng: &mut impl Rng, items: &mut [T]) {
    items.shuffle(rng);
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::*;

    fn rng() -> StdRng {
        StdRng::seed_from_u64(7)
    }

    #[test]
    fn bounds_are_included() {
        let mut rng = rng();
        let seen: std::collections::BTreeSet<i64> =
            (0..200).map(|_| number(&mut rng, -1, 1).unwrap()).collect();
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [-1, 0, 1]);
        assert_eq!(number(&mut rng, i64::MIN, i64::MIN), Ok(i64::MIN));
        assert!(number(&mut rng, i64::MIN, i64::MAX).is_ok());
        assert_eq!(number(&mut rng, 2, 1), Err(Refused::Reversed));
    }

    #[test]
    fn nobody_wins_twice_and_entering_twice_does_not_help() {
        let mut rng = rng();
        for _ in 0..50 {
            let mut won = draw(&mut rng, &[5, 5, 5, 6, 7], 3).unwrap();
            won.sort_unstable();
            assert_eq!(won, [5, 6, 7]);
        }
        assert_eq!(draw(&mut rng, &[5, 5], 2), Err(Refused::TooMany(1)));
        assert_eq!(draw::<u64>(&mut rng, &[], 1), Err(Refused::Empty));
    }

    #[test]
    fn drawing_is_fair() {
        let mut rng = rng();
        let mut wins = [0_u32; 5];
        for _ in 0..10_000 {
            for winner in draw(&mut rng, &[0_usize, 1, 2, 3, 4], 2).unwrap() {
                wins[winner] += 1;
            }
        }
        // 4000 expected; the standard deviation is about 49.
        assert!(
            wins.iter().all(|won| (3750..=4250).contains(won)),
            "{wins:?}"
        );
    }

    #[test]
    fn weights_shift_the_chance() {
        let mut rng = rng();
        let items = [("a", 9), ("b", 1)];
        let a = (0..5000)
            .filter(|_| *weighted(&mut rng, &items).unwrap() == "a")
            .count();
        assert!((4350..=4650).contains(&a), "{a}");
        assert_eq!(weighted(&mut rng, &[("a", 0)]), Err(Refused::Weight));
    }
}
