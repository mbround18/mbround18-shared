//! Tabletop dice notation: parse a formula, roll it with your own randomness, and explain,
//! reshape or replay the result.
//!
//! ```
//! use mbr_dice::{DiceFormula, PlaceholderBindings, ResolutionKind, resolve};
//! use rand_chacha::ChaCha20Rng;
//! use rand_core::SeedableRng;
//!
//! # fn main() -> mbr_dice::Result<()> {
//! let formula = DiceFormula::parse("4d6kh3 + STAT")?;
//! let bindings = PlaceholderBindings::from([("STAT".to_string(), 2.0)]);
//! // A fixed seed for the example; a real roll seeds from the operating system.
//! let mut rng = ChaCha20Rng::seed_from_u64(7);
//!
//! let roll = resolve(&formula, &bindings, &mut rng)?;
//! assert_eq!(roll.dice.len(), 4);
//! assert!(matches!(roll.kind, ResolutionKind::Total(total) if (5.0..=20.0).contains(&total)));
//! # Ok(())
//! # }
//! ```
//!
//! Formulas can come from anyone: length, nesting, dice and rerolls are all limited, and going
//! over a limit is an error. The grammar and the order modifiers apply in are in
//! `docs/guides/dice.md`.

mod ast;
mod breakdown;
mod draw;
mod error;
mod eval;
mod keywords;
mod options;
mod parser;
mod replay;
mod rewrite;
#[cfg(test)]
mod testing;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use breakdown::{Addend, AddendKind, Breakdown, breakdown, breakdown_with};
pub use error::FormulaError;
pub use eval::{MAX_ITERATIONS_PER_DIE, MAX_TOTAL_DICE, PlaceholderBindings, resolve};
pub use options::{Dialect, Limits, ParseOptions};
pub use parser::{MAX_FORMULA_LEN, MAX_LABEL_LEN, MAX_LISTED_FACES, MAX_NESTING};
pub use replay::{Recorded, ReplayEdit, lowest_die, replay, replay_with};
pub use rewrite::{AddModifier, TermEdit, TermView, rewrite_dice_terms, rewrite_dice_terms_with};

use ast::FaceRange;

/// This crate's error, under the name the other shared crates use.
pub type Error = FormulaError;

/// A result with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

/// A formula that has been parsed. Parsing is the only way to get one, so holding one means its
/// text is valid. It rolls with the options it was parsed with.
#[derive(Debug, Clone, PartialEq)]
pub struct DiceFormula {
    pub(crate) source: String,
    pub(crate) ast: ast::Expr,
    pub(crate) options: ParseOptions,
}

impl DiceFormula {
    /// Parses a formula such as `2d20kh1 + 5`.
    ///
    /// # Errors
    /// [`FormulaError::ParseError`] when any of the text isn't understood, or is longer or more
    /// nested than allowed.
    pub fn parse(source: &str) -> Result<Self> {
        Self::parse_with(source, ParseOptions::default())
    }

    /// [`parse`](Self::parse), in another dialect or with stricter limits.
    ///
    /// ```
    /// use mbr_dice::{DiceFormula, ParseOptions};
    ///
    /// assert!(DiceFormula::parse("1d20000").is_ok());
    /// assert!(DiceFormula::parse_with("1d20", ParseOptions::THUNDERFORGE).is_ok());
    /// ```
    ///
    /// # Errors
    /// As for [`parse`](Self::parse). A die's size is only checked when it is rolled.
    pub fn parse_with(source: &str, options: ParseOptions) -> Result<Self> {
        let options = ParseOptions {
            limits: options.limits.capped(),
            ..options
        };
        Ok(Self {
            source: source.to_string(),
            ast: parser::parse(source, options)?,
            options,
        })
    }

    /// The text it was parsed from.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }
}

/// The kind of a die.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DieSides {
    /// Faces 1 to this number.
    Numeric(u32),
    /// -1, 0 or 1.
    Fate,
    /// 0 (tails) or 1 (heads).
    Coin,
    /// The faces listed in the formula, as written. A repeated face is likelier.
    Faces(Vec<i64>),
}

impl DieSides {
    pub(crate) fn range(&self) -> FaceRange {
        let (lowest, highest) = match self {
            Self::Numeric(n) => (1, i64::from(*n)),
            Self::Fate => (-1, 1),
            Self::Coin => (0, 1),
            Self::Faces(faces) => (
                faces.iter().copied().min().unwrap_or(0),
                faces.iter().copied().max().unwrap_or(0),
            ),
        };
        FaceRange { lowest, highest }
    }

    pub(crate) fn has_face(&self, face: i64) -> bool {
        if let Self::Faces(faces) = self {
            return faces.contains(&face);
        }
        let range = self.range();
        range.lowest <= face && face <= range.highest
    }
}

/// Why a die was rolled again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChainStep {
    /// The new roll replaces what the die had so far.
    Reroll,
    /// The new roll adds to the die.
    Explode,
    /// The new roll less 1 adds to the die.
    Penetrate,
    /// The new roll is taken off the die.
    Implode,
}

/// One die, with everything it rolled.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DieOutcome {
    /// The kind of die.
    pub sides: DieSides,
    /// The face each roll showed, in order: the first, then each extra roll.
    pub rolls: Vec<i64>,
    /// Why each roll after the first was made: `steps[i]` explains `rolls[i + 1]`. A record
    /// stored without steps reads every extra roll as a reroll.
    #[serde(default)]
    pub steps: Vec<ChainStep>,
    /// `false` when a keep or drop left this die out of the result.
    pub kept: bool,
    /// What the die is worth: its [`counted`](Self::counted) rolls added up, or taken off, as
    /// `steps` says, each clamped by `min` and `max`.
    pub final_value: i64,
    /// The label of its dice term. It is text from the formula, so escape it before showing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl DieOutcome {
    /// The faces of the rolls that count: the last reroll, or the first roll if there was none,
    /// and every roll added or taken off after it.
    #[must_use]
    pub fn counted(&self) -> &[i64] {
        &self.rolls[self.counted_from()..]
    }

    /// What the die showed, before `min` and `max`: its [`counted`](Self::counted) rolls added up,
    /// or taken off, as `steps` says. This is the number to show on a die.
    ///
    /// A die stored without steps reads as rerolled, so it is worth its last roll.
    #[must_use]
    pub fn natural_value(&self) -> i64 {
        if self.rolls.is_empty() {
            return self.final_value;
        }
        self.worths(|roll| roll)
            .into_iter()
            .fold(0, i64::saturating_add)
    }

    /// What each roll that counts is worth, with `clamp` applied. Saturating, because a stored
    /// die can hold any number.
    pub(crate) fn worths(&self, clamp: impl Fn(i64) -> i64) -> Vec<i64> {
        let start = self.counted_from();
        let steps = self.steps.get(start..).unwrap_or_default();
        self.counted()
            .iter()
            .enumerate()
            .map(|(i, &face)| {
                // The step before a roll explains it. The first roll that counts stands alone.
                match i.checked_sub(1).and_then(|i| steps.get(i)) {
                    Some(ChainStep::Penetrate) => clamp(face.saturating_sub(1)),
                    Some(ChainStep::Implode) => clamp(face).saturating_neg(),
                    _ => clamp(face),
                }
            })
            .collect()
    }

    fn counted_from(&self) -> usize {
        if self.steps.len() + 1 == self.rolls.len() {
            self.steps
                .iter()
                .rposition(|step| *step == ChainStep::Reroll)
                .map_or(0, |i| i + 1)
        } else {
            self.rolls.len().saturating_sub(1)
        }
    }
}

/// What a roll came to. The formula decides which: one that counts successes gives a count.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ResolutionKind {
    /// The formula's value.
    Total(f64),
    /// Successes less failures, which can be negative.
    SuccessCount(i64),
}

/// A finished roll. Its JSON form is safe to store and [`replay`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RollResolution {
    /// The formula as written. The values its placeholders had are not recorded here.
    pub formula: String,
    /// Every die, dropped ones included, in the order they were rolled.
    pub dice: Vec<DieOutcome>,
    /// The result.
    pub kind: ResolutionKind,
}
