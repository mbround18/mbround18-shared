//! A roll as arithmetic someone can follow.
//!
//! This reads the formula again and pairs its dice terms with the roll's dice, in the order they
//! were rolled. A product, a pool, a function or a nested die has no such reading and gives
//! `None`: show `formula = total` for those, rather than parts that don't add up.

use crate::ast::{BinOp, DiceTerm, Expr, Modifier, Sides};
use crate::eval::{fix_modifiers, is_extra, is_success, tested_values};
use crate::parser::whole;
use crate::{
    Dialect, DiceFormula, DieSides, ParseOptions, PlaceholderBindings, ResolutionKind,
    RollResolution,
};

/// A resolved roll, explained.
#[derive(Debug, Clone, PartialEq)]
pub enum Breakdown {
    /// A sum or difference of dice terms and constants.
    Sum(Vec<Addend>),
    /// For a roll that counts successes: whether each die, in order, succeeded. An exploded die
    /// is one entry here even if several of its rolls succeeded.
    Successes(Vec<bool>),
}

/// One part of a sum.
#[derive(Debug, Clone, PartialEq)]
pub struct Addend {
    /// Whether it is taken away. A bonus of -1 is `negative` with a value of 1.
    pub negative: bool,
    /// What it is.
    pub kind: AddendKind,
    /// Its label in the formula.
    pub label: Option<String>,
}

/// What a part of a sum is.
#[derive(Debug, Clone, PartialEq)]
pub enum AddendKind {
    /// A kept die.
    Die {
        /// Its place in [`RollResolution::dice`].
        index: usize,
        /// Its final value.
        value: i64,
    },
    /// A number, or the value of a placeholder.
    Constant {
        /// Never negative: the sign is the addend's.
        value: f64,
        /// The placeholder's name.
        placeholder: Option<String>,
    },
}

/// Explains `resolution`, the result of rolling `formula` with `bindings`.
///
/// `None` when the formula is neither a plain sum nor a single term with `cs`, `ds` or `cf`, or when
/// the resolution doesn't fit it.
#[must_use]
pub fn breakdown(
    formula: &str,
    resolution: &RollResolution,
    bindings: &PlaceholderBindings,
) -> Option<Breakdown> {
    breakdown_with(formula, resolution, bindings, ParseOptions::default())
}

/// [`breakdown`], reading `formula` with the options it was rolled with.
#[must_use]
pub fn breakdown_with(
    formula: &str,
    resolution: &RollResolution,
    bindings: &PlaceholderBindings,
    options: ParseOptions,
) -> Option<Breakdown> {
    let parsed = DiceFormula::parse_with(formula, options).ok()?;
    let mut walk = Walk {
        resolution,
        bindings,
        dialect: options.dialect,
        cursor: 0,
        addends: Vec::new(),
    };

    if let ResolutionKind::SuccessCount(_) = resolution.kind {
        let Expr::Dice(term) = &parsed.ast else {
            return None;
        };
        let marks = walk.successes(term)?;
        return (walk.cursor == resolution.dice.len()).then_some(Breakdown::Successes(marks));
    }

    walk.sum(&parsed.ast, false)?;
    (walk.cursor == resolution.dice.len()).then_some(Breakdown::Sum(walk.addends))
}

struct Walk<'a> {
    resolution: &'a RollResolution,
    bindings: &'a PlaceholderBindings,
    dialect: Dialect,
    /// The next die of the resolution a dice term will claim.
    cursor: usize,
    addends: Vec<Addend>,
}

impl Walk<'_> {
    fn sum(&mut self, expr: &Expr, negative: bool) -> Option<()> {
        match expr {
            Expr::Number(n) => self.constant(*n, None, negative),
            Expr::Placeholder(name) => {
                let value = *self.bindings.get(name)?;
                self.constant(value, Some(name.clone()), negative)
            }
            // The parser only labels a number or a placeholder this way, so it adds one part.
            Expr::Labelled(inner, label) => {
                self.sum(inner, negative)?;
                self.addends.last_mut()?.label = Some(label.clone());
                Some(())
            }
            Expr::Neg(inner) => self.sum(inner, !negative),
            Expr::BinOp(lhs, op, rhs) => match op {
                BinOp::Add => {
                    self.sum(lhs, negative)?;
                    self.sum(rhs, negative)
                }
                BinOp::Sub => {
                    self.sum(lhs, negative)?;
                    self.sum(rhs, !negative)
                }
                BinOp::Mul | BinOp::Div => None,
            },
            Expr::Dice(term) => {
                if term.modifiers.iter().any(Modifier::counts) {
                    return None;
                }
                let start = self.claim(term)?;
                for index in start..self.cursor {
                    let die = &self.resolution.dice[index];
                    if die.kept {
                        self.addends.push(Addend {
                            negative,
                            kind: AddendKind::Die {
                                index,
                                value: die.final_value,
                            },
                            label: term.label.clone(),
                        });
                    }
                }
                Some(())
            }
            Expr::MathFn(..) | Expr::Pool(..) => None,
        }
    }

    fn constant(&mut self, value: f64, placeholder: Option<String>, negative: bool) -> Option<()> {
        if !value.is_finite() {
            return None;
        }
        self.addends.push(Addend {
            negative: negative != (value < 0.0),
            kind: AddendKind::Constant {
                value: value.abs(),
                placeholder,
            },
            label: None,
        });
        Some(())
    }

    /// Whether each die of a term with `cs`, `ds` or `cf` succeeded: one of its rolls matched
    /// `cs` or `ds`, or with `cf` alone, none matched. The other ways of counting have no such mark.
    fn successes(&mut self, term: &DiceTerm) -> Option<Vec<bool>> {
        let modifiers = &fix_modifiers(&term.modifiers, self.bindings).ok()?;
        if modifiers.iter().any(|m| {
            m.counts()
                && !matches!(
                    m,
                    Modifier::CountSuccesses(_)
                        | Modifier::ExtraSuccess(_)
                        | Modifier::CountFailures(_)
                )
        }) {
            return None;
        }
        let has_successes = modifiers
            .iter()
            .any(|m| matches!(m, Modifier::CountSuccesses(_) | Modifier::ExtraSuccess(_)));
        if !has_successes && !modifiers.iter().any(Modifier::counts) {
            return None;
        }
        let start = self.claim(term)?;
        let marks = self.resolution.dice[start..self.cursor]
            .iter()
            .map(|die| {
                let faces = die.sides.range();
                let mut rolls = match self.dialect {
                    Dialect::Standard => tested_values(die, modifiers, self.dialect),
                    // An exploded die stored without steps still has its worth.
                    Dialect::ThunderForge => vec![die.final_value],
                }
                .into_iter();
                let succeeded = if has_successes {
                    rolls.any(|roll| {
                        modifiers
                            .iter()
                            .any(|m| is_success(*m, roll, faces) || is_extra(*m, roll, faces))
                    })
                } else {
                    !rolls.any(|roll| {
                        modifiers.iter().any(
                            |m| matches!(m, Modifier::CountFailures(c) if c.matches(roll, faces)),
                        )
                    })
                };
                die.kept && succeeded
            })
            .collect();
        Some(marks)
    }

    /// Claims the term's dice from the resolution, checking their count and
    /// sides. Answers the index of the first.
    fn claim(&mut self, term: &DiceTerm) -> Option<usize> {
        let count = self.whole(&term.count)?;
        let sides = match &term.sides {
            Sides::Fate => DieSides::Fate,
            Sides::Coin => DieSides::Coin,
            Sides::Faces(faces) => DieSides::Faces(faces.clone()),
            Sides::Numeric(expr) => DieSides::Numeric(u32::try_from(self.whole(expr)?).ok()?),
        };
        let count = usize::try_from(count).ok()?;
        let start = self.cursor;
        let end = start.checked_add(count)?;
        let dice = self.resolution.dice.get(start..end)?;
        if dice.iter().any(|die| die.sides != sides) {
            return None;
        }
        self.cursor = end;
        Some(start)
    }

    /// A dice count or size: a number or a bound placeholder. A nested die
    /// would put its own dice in front of this term's, so it is refused.
    fn whole(&self, expr: &Expr) -> Option<i64> {
        let value = match expr {
            Expr::Number(n) => *n,
            Expr::Placeholder(name) => *self.bindings.get(name)?,
            Expr::Labelled(inner, _) => return self.whole(inner),
            _ => return None,
        };
        whole(value)
    }
}

#[cfg(test)]
#[path = "breakdown_tests.rs"]
mod tests;
