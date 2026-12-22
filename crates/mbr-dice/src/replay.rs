//! Rolls a stored roll again, keeping its dice.
//!
//! The recorded dice go back through the evaluator in place of fresh draws, so keeps, drops,
//! clamps and counting are worked out by the same code as the first time. A recorded die keeps
//! its whole chain. Only a die the recording doesn't have is drawn.

use std::collections::VecDeque;

use rand_core::Rng;

use crate::eval::{PlaceholderBindings, resolve_with};
use crate::{
    ChainStep, DiceFormula, DieOutcome, DieSides, FormulaError, ParseOptions, RollResolution, draw,
};

/// A roll as it was stored.
#[derive(Debug, Clone, Copy)]
pub struct Recorded<'a> {
    /// The formula it was rolled with.
    pub formula: &'a str,
    /// The values its placeholders had.
    pub bindings: &'a PlaceholderBindings,
    /// The result.
    pub resolution: &'a RollResolution,
}

/// What to change while replaying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayEdit {
    /// Nothing: every die stays as it fell.
    None,
    /// Roll the die at this place in [`RollResolution::dice`] once more and use the new face,
    /// whatever it is.
    RerollDie(usize),
}

/// The place in [`RollResolution::dice`] of the lowest die with this many sides, the first of
/// them on a tie.
#[must_use]
pub fn lowest_die(resolution: &RollResolution, sides: u32) -> Option<usize> {
    resolution
        .dice
        .iter()
        .enumerate()
        .filter(|(_, die)| die.sides == DieSides::Numeric(sides))
        .min_by_key(|(i, die)| (die.final_value, *i))
        .map(|(i, _)| i)
}

/// Rolls `original` again through `reshaped`, or its own formula, after applying `edit`.
///
/// `reshaped` must have the same dice terms in the same order, each with at least as many dice
/// as recorded; dice beyond those are drawn from `rng`.
///
/// # Errors
/// [`FormulaError::ReplayMismatch`] when the recording and the formula don't fit together, and
/// anything [`resolve`](crate::resolve) can fail with.
pub fn replay<R: Rng>(
    original: Recorded<'_>,
    reshaped: Option<&str>,
    edit: ReplayEdit,
    rng: &mut R,
) -> Result<RollResolution, FormulaError> {
    replay_with(original, reshaped, edit, rng, ParseOptions::default())
}

/// [`replay`], reading both formulas with the options the first was rolled with.
///
/// # Errors
/// As for [`replay`].
pub fn replay_with<R: Rng>(
    original: Recorded<'_>,
    reshaped: Option<&str>,
    edit: ReplayEdit,
    rng: &mut R,
    options: ParseOptions,
) -> Result<RollResolution, FormulaError> {
    let source = DiceFormula::parse_with(original.formula, options)?;
    let mut dice = original.resolution.dice.clone();
    if dice
        .iter()
        .any(|die| die.rolls.is_empty() || die.rolls.iter().any(|roll| !die.sides.has_face(*roll)))
    {
        return Err(mismatch("a recorded die shows a face it doesn't have"));
    }

    // Pass one finds how many dice each term rolled. It draws nothing: every die comes from the
    // recording, or the pass fails.
    let mut flat = Flat {
        dice: dice.iter().cloned().collect(),
        sizes: Vec::new(),
        left_in_term: 0,
    };
    resolve_with(&source, original.bindings, rng, Some(&mut flat))?;
    if !flat.dice.is_empty() {
        return Err(mismatch("more dice were recorded than the formula rolls"));
    }

    if let ReplayEdit::RerollDie(i) = edit {
        let chosen = dice
            .get_mut(i)
            .ok_or_else(|| mismatch("there is no such die to reroll"))?;
        reroll(chosen, rng);
    }

    let mut groups = Vec::with_capacity(flat.sizes.len());
    let mut rest = dice.into_iter();
    for size in &flat.sizes {
        groups.push(rest.by_ref().take(*size).collect::<VecDeque<_>>());
    }
    let mut grouped = Grouped {
        groups,
        next: 0,
        current: None,
    };
    let target = match reshaped {
        Some(formula) => DiceFormula::parse_with(formula, options)?,
        None => source,
    };
    let resolution = resolve_with(&target, original.bindings, rng, Some(&mut grouped))?;
    if grouped.next != grouped.groups.len() {
        return Err(mismatch(
            "the formula has fewer dice terms than were recorded",
        ));
    }
    Ok(resolution)
}

/// Where the evaluator takes a term's dice from, before drawing fresh ones.
pub(crate) trait DrawSource {
    /// A dice term is about to roll `count` dice of `sides`.
    fn begin_term(&mut self, count: u32, sides: &DieSides) -> Result<(), FormulaError>;
    /// The next recorded die of the current term, or `None` to draw one.
    fn next_die(&mut self) -> Option<DieOutcome>;
}

fn mismatch(why: &str) -> FormulaError {
    FormulaError::ReplayMismatch(why.to_string())
}

/// Rolls `die` once more. Being a reroll, the new face replaces everything before it, and the
/// term's own rerolls and explosions don't act on it.
fn reroll<R: Rng>(die: &mut DieOutcome, rng: &mut R) {
    // A chain stored without steps already reads as rerolls, so leave it without.
    if die.steps.len() + 1 == die.rolls.len() {
        die.steps.push(ChainStep::Reroll);
    }
    die.rolls.push(draw::face(&die.sides, rng));
}

/// Pass one: the recorded dice in one line, taken a term at a time.
struct Flat {
    dice: VecDeque<DieOutcome>,
    sizes: Vec<usize>,
    left_in_term: usize,
}

impl DrawSource for Flat {
    fn begin_term(&mut self, count: u32, sides: &DieSides) -> Result<(), FormulaError> {
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        if self.dice.len() < count {
            return Err(mismatch("fewer dice were recorded than the formula rolls"));
        }
        if self.dice.iter().take(count).any(|d| d.sides != *sides) {
            return Err(mismatch("a recorded die has the wrong number of sides"));
        }
        self.sizes.push(count);
        self.left_in_term = count;
        Ok(())
    }

    fn next_die(&mut self) -> Option<DieOutcome> {
        if self.left_in_term == 0 {
            return None;
        }
        self.left_in_term -= 1;
        self.dice.pop_front()
    }
}

/// Pass two: each term's recorded dice, then fresh ones if it rolls more.
struct Grouped {
    groups: Vec<VecDeque<DieOutcome>>,
    next: usize,
    current: Option<usize>,
}

impl DrawSource for Grouped {
    fn begin_term(&mut self, count: u32, sides: &DieSides) -> Result<(), FormulaError> {
        let group = self
            .groups
            .get(self.next)
            .ok_or_else(|| mismatch("the formula has more dice terms than were recorded"))?;
        if usize::try_from(count).is_ok_and(|count| count < group.len()) {
            return Err(mismatch("a term rolls fewer dice than were recorded"));
        }
        if group.iter().any(|d| d.sides != *sides) {
            return Err(mismatch("a term's die has changed its sides"));
        }
        self.current = Some(self.next);
        self.next += 1;
        Ok(())
    }

    fn next_die(&mut self) -> Option<DieOutcome> {
        self.groups[self.current?].pop_front()
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
