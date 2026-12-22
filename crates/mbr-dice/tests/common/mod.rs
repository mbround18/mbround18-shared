//! Scripted dice for the integration tests.

#![allow(dead_code, unreachable_pub)]

use std::convert::Infallible;

use mbr_dice::{DiceFormula, PlaceholderBindings, ResolutionKind, RollResolution, resolve};

/// Rolls exactly these faces of numeric dice, in order, and panics if asked for more.
pub struct Faces<'a>(std::slice::Iter<'a, u32>);

impl<'a> Faces<'a> {
    pub fn new(faces: &'a [u32]) -> Self {
        Self(faces.iter())
    }

    pub fn left(&self) -> usize {
        self.0.len()
    }
}

impl rand_core::TryRng for Faces<'_> {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        Ok(self.0.next().expect("the script has another face") - 1)
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        self.try_next_u32().map(u64::from)
    }

    fn try_fill_bytes(&mut self, _: &mut [u8]) -> Result<(), Infallible> {
        unreachable!("dice only draw words")
    }
}

/// Rolls `formula` on `faces`, all of which must be used.
pub fn roll(formula: &str, faces: &[u32]) -> RollResolution {
    let parsed = DiceFormula::parse(formula).unwrap_or_else(|e| panic!("{formula}: {e}"));
    let mut rng = Faces::new(faces);
    let roll = resolve(&parsed, &PlaceholderBindings::new(), &mut rng)
        .unwrap_or_else(|e| panic!("{formula}: {e}"));
    assert_eq!(rng.left(), 0, "{formula} left faces unused");
    roll
}

pub const fn total(value: f64) -> ResolutionKind {
    ResolutionKind::Total(value)
}

pub const fn successes(count: i64) -> ResolutionKind {
    ResolutionKind::SuccessCount(count)
}
