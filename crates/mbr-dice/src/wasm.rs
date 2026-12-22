//! Exports for a page that rolls its own dice.
//!
//! These run the same parser and evaluator as the native crate, so a page and a server accept
//! the same formulas and give the same roll for the same seed. Exports only reach JavaScript
//! from a `cdylib`, so a consumer builds a small one that has `pub use mbr_dice::wasm::*;`.
//!
//! The caller brings the randomness here too: a seed, fresh from `crypto.getRandomValues` for a
//! real roll and fixed in a test.

use std::collections::HashMap;

use wasm_bindgen::prelude::*;

use crate::{DiceFormula, Recorded, ReplayEdit, RollResolution, lowest_die, replay, resolve};

/// xoshiro128** (Blackman and Vigna): small, fast, and good enough for dice
/// whose seed is the browser's own cryptographic randomness.
struct Xoshiro128 {
    s: [u32; 4],
}

impl Xoshiro128 {
    fn new(seed: &[u32]) -> Self {
        let mut s = [0x9e37_79b9, 0x243f_6a88, 0xb7e1_5162, 0x1234_5678];
        for (slot, word) in s.iter_mut().zip(seed) {
            *slot ^= *word;
        }
        // All-zero is the one state the generator never leaves.
        if s == [0; 4] {
            s[0] = 1;
        }
        Self { s }
    }

    const fn step(&mut self) -> u32 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 9;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(11);
        result
    }
}

impl rand_core::TryRng for Xoshiro128 {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(self.step())
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok((u64::from(self.step()) << 32) | u64::from(self.step()))
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Self::Error> {
        for chunk in dest.chunks_mut(4) {
            let bytes = self.step().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

/// `validateFormula`: whether the formula parses. No dice are rolled.
#[must_use]
#[wasm_bindgen(js_name = validateFormula)]
pub fn validate_formula(formula: &str) -> bool {
    DiceFormula::parse(formula).is_ok()
}

/// `roll`: rolls `formula` with draws from `seed`, and gives the [`RollResolution`] as JSON.
/// `bindings` is a JSON object of placeholder names and numbers, or empty.
///
/// # Errors
/// Throws the [`FormulaError`](crate::FormulaError)'s message.
#[wasm_bindgen]
pub fn roll(formula: &str, bindings: &str, seed: &[u32]) -> Result<String, JsError> {
    let parsed = DiceFormula::parse(formula).map_err(|e| JsError::new(&e.to_string()))?;
    let bindings = parse_bindings(bindings).map_err(|e| JsError::new(&e))?;
    let mut rng = Xoshiro128::new(seed);
    let resolution =
        resolve(&parsed, &bindings, &mut rng).map_err(|e| JsError::new(&e.to_string()))?;
    serde_json::to_string(&resolution).map_err(|e| JsError::new(&e.to_string()))
}

/// `replayRoll`: rolls a stored roll again, keeping its dice, and gives the new one as JSON.
///
/// `detail` is the stored JSON, `reshaped` a formula to replay it through, and `reroll_die` the
/// place of a die to roll once more.
///
/// # Errors
/// Throws the [`FormulaError`](crate::FormulaError)'s message, or why the JSON doesn't read.
#[expect(
    clippy::needless_pass_by_value,
    reason = "an optional string crosses from JavaScript by value"
)]
#[wasm_bindgen(js_name = replayRoll)]
pub fn replay_roll(
    formula: &str,
    bindings: &str,
    detail: &str,
    reshaped: Option<String>,
    reroll_die: Option<u32>,
    seed: &[u32],
) -> Result<String, JsError> {
    replay_inner(
        formula,
        bindings,
        detail,
        reshaped.as_deref(),
        reroll_die,
        seed,
    )
    .map_err(|e| JsError::new(&e))
}

/// `lowestDie`: the place of the lowest die with this many sides in `detail`, a stored roll.
#[must_use]
#[wasm_bindgen(js_name = lowestDie)]
pub fn lowest_die_js(detail: &str, sides: u32) -> Option<u32> {
    let resolution: RollResolution = serde_json::from_str(detail).ok()?;
    lowest_die(&resolution, sides).and_then(|i| u32::try_from(i).ok())
}

fn parse_bindings(bindings: &str) -> Result<HashMap<String, f64>, String> {
    if bindings.trim().is_empty() {
        Ok(HashMap::new())
    } else {
        serde_json::from_str(bindings).map_err(|e| e.to_string())
    }
}

fn replay_inner(
    formula: &str,
    bindings: &str,
    detail: &str,
    reshaped: Option<&str>,
    reroll_die: Option<u32>,
    seed: &[u32],
) -> Result<String, String> {
    let bindings = parse_bindings(bindings)?;
    let resolution: RollResolution = serde_json::from_str(detail).map_err(|e| e.to_string())?;
    let edit = match reroll_die.map(usize::try_from) {
        Some(Ok(i)) => ReplayEdit::RerollDie(i),
        Some(Err(e)) => return Err(e.to_string()),
        None => ReplayEdit::None,
    };
    let recorded = Recorded {
        formula,
        bindings: &bindings,
        resolution: &resolution,
    };
    let out =
        replay(recorded, reshaped, edit, &mut Xoshiro128::new(seed)).map_err(|e| e.to_string())?;
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_rolls_the_same_dice_twice() {
        let a = {
            let f = DiceFormula::parse("4d6kh3").unwrap();
            resolve(&f, &HashMap::new(), &mut Xoshiro128::new(&[7, 8, 9, 10])).unwrap()
        };
        let b = {
            let f = DiceFormula::parse("4d6kh3").unwrap();
            resolve(&f, &HashMap::new(), &mut Xoshiro128::new(&[7, 8, 9, 10])).unwrap()
        };
        assert_eq!(a, b);
        assert_eq!(a.dice.len(), 4);
    }

    #[test]
    fn an_all_zero_seed_still_rolls() {
        let mut rng = Xoshiro128::new(&[0x9e37_79b9, 0x243f_6a88, 0xb7e1_5162, 0x1234_5678]);
        // A stuck generator answers 0 for ever; this one moves off it.
        assert!((0..8).map(|_| rng.step()).any(|word| word != 0));
    }

    #[test]
    fn a_replay_through_the_facade_keeps_the_other_dice() {
        let f = DiceFormula::parse("2d20kh1 + MODIFIER").unwrap();
        let bindings = HashMap::from([("MODIFIER".to_string(), 3.0)]);
        let first = resolve(&f, &bindings, &mut Xoshiro128::new(&[1, 2, 3, 4])).unwrap();
        let detail = serde_json::to_string(&first).unwrap();
        let lowest = lowest_die_js(&detail, 20).unwrap();
        let out = replay_inner(
            "2d20kh1 + MODIFIER",
            r#"{"MODIFIER": 3}"#,
            &detail,
            None,
            Some(lowest),
            &[5, 6, 7, 8],
        )
        .unwrap();
        let out: RollResolution = serde_json::from_str(&out).unwrap();
        let other = 1 - lowest as usize;
        assert_eq!(out.dice[other].rolls, first.dice[other].rolls);
        assert_eq!(out.dice[lowest as usize].rolls.len(), 2);

        let wider = replay_inner(
            "2d20kh1 + MODIFIER",
            r#"{"MODIFIER": 3}"#,
            &detail,
            Some("3d20kh1 + MODIFIER"),
            None,
            &[5, 6, 7, 8],
        )
        .unwrap();
        let wider: RollResolution = serde_json::from_str(&wider).unwrap();
        assert_eq!(wider.dice.len(), 3);
        assert!(replay_inner("1d20", "", &detail, None, None, &[1]).is_err());
        assert_eq!(lowest_die_js("not json", 20), None);
    }

    #[test]
    fn validate_accepts_what_parses() {
        assert!(validate_formula("1d20 + STAT + MODIFIERS"));
        assert!(!validate_formula("1d20 +"));
    }
}
