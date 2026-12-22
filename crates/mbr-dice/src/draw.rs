//! One draw from the caller's randomness to one face of a die.

use rand_core::Rng;

use crate::DieSides;

/// How many draws in a row may be refused. Real randomness gets here less than once in 2^64
/// dice; a stuck generator must not hang the roll.
const MAX_REDRAWS: u32 = 64;

/// Rolls one die, every face equally likely.
pub(crate) fn face<R: Rng>(sides: &DieSides, rng: &mut R) -> i64 {
    match sides {
        DieSides::Numeric(n) => 1 + i64::from(below((*n).max(1), rng)),
        DieSides::Fate => i64::from(below(3, rng)) - 1,
        DieSides::Coin => i64::from(below(2, rng)),
        DieSides::Faces(faces) => {
            // The parser allows neither an empty list nor a long one.
            let count = u32::try_from(faces.len()).unwrap_or(u32::MAX).max(1);
            let index = usize::try_from(below(count, rng)).unwrap_or(0);
            faces.get(index).copied().unwrap_or(0)
        }
    }
}

/// A number under `n`. The remainder alone would favour the low ones, because 2^32 draws don't
/// divide evenly among `n`, so draws past the last whole multiple of `n` are thrown away.
fn below<R: Rng>(n: u32, rng: &mut R) -> u32 {
    let highest_fair = u32::MAX - (u32::MAX % n + 1) % n;
    let mut draw = rng.next_u32();
    for _ in 0..MAX_REDRAWS {
        if draw <= highest_fair {
            break;
        }
        draw = rng.next_u32();
    }
    draw % n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Cycle;

    #[test]
    fn a_draw_in_the_biased_range_is_redrawn() {
        // 2^32 = 6 * 715_827_882 + 4, so the last four draws are unfair on a d6.
        for unfair in u32::MAX - 3..=u32::MAX {
            let mut rng = Cycle::new(vec![unfair, 1]);
            assert_eq!(face(&DieSides::Numeric(6), &mut rng), 2);
            assert_eq!(rng.drawn(), 2);
        }
        let mut rng = Cycle::new(vec![u32::MAX - 4]);
        assert_eq!(face(&DieSides::Numeric(6), &mut rng), 6);
        assert_eq!(rng.drawn(), 1);
    }

    #[test]
    fn a_size_that_divides_evenly_never_redraws() {
        for n in [1, 2, 4, 8, 256] {
            let mut rng = Cycle::new(vec![u32::MAX]);
            assert_eq!(face(&DieSides::Numeric(n), &mut rng), i64::from(n));
            assert_eq!(rng.drawn(), 1);
        }
    }

    #[test]
    fn a_stuck_generator_still_gives_a_face() {
        let mut rng = Cycle::new(vec![u32::MAX]);
        assert!((1..=6).contains(&face(&DieSides::Numeric(6), &mut rng)));
        assert!((-1..=1).contains(&face(&DieSides::Fate, &mut rng)));
    }
}
