//! Rolls a parsed formula.
//!
//! A term's modifiers apply in a fixed order, however they are written: rerolls, explosions,
//! implosion, clamps, keep and drop, counting.

use std::cmp::Ordering;
use std::collections::HashMap;

use rand_core::Rng;

use crate::ast::{
    Amount, BinOp, Condition, DiceTerm, ExplodeKind, Expr, FaceRange, MathFn, Modifier, Sides,
};
use crate::error::FormulaError;
use crate::parser::{compounds, whole};
use crate::replay::DrawSource;
use crate::{
    ChainStep, Dialect, DiceFormula, DieOutcome, DieSides, ParseOptions, ResolutionKind,
    RollResolution, draw,
};

/// The most dice one roll may use, rerolls and explosions included.
pub const MAX_TOTAL_DICE: u32 = 1_000;

/// The most times one die may be rerolled or explode. This is what stops `1d6x>=1`.
pub const MAX_ITERATIONS_PER_DIE: u32 = 100;

/// The value of each placeholder, by name.
pub type PlaceholderBindings = HashMap<String, f64>;

struct EvalCtx<'a, R: Rng> {
    rng: &'a mut R,
    bindings: &'a PlaceholderBindings,
    dice: Vec<DieOutcome>,
    total_dice_rolled: u32,
    options: ParseOptions,
    /// Recorded dice to use before drawing new ones, during a replay.
    source: Option<&'a mut dyn DrawSource>,
}

impl<R: Rng> EvalCtx<'_, R> {
    const fn take_dice_budget(&mut self, count: u32) -> Result<(), FormulaError> {
        self.total_dice_rolled = self.total_dice_rolled.saturating_add(count);
        if self.total_dice_rolled > self.options.limits.max_dice {
            return Err(FormulaError::DiceCountExceeded);
        }
        Ok(())
    }
}

/// What part of a formula came to. `success_count` is set when it counts successes, and the
/// whole formula's decides the kind of result.
struct ExprValue {
    value: f64,
    success_count: Option<i64>,
}

impl ExprValue {
    const fn total(value: f64) -> Self {
        Self {
            value,
            success_count: None,
        }
    }

    const fn finite(self) -> Result<Self, FormulaError> {
        if self.value.is_finite() {
            Ok(self)
        } else {
            Err(FormulaError::NonFiniteResult)
        }
    }
}

/// Rolls `formula`, drawing every die from `rng` and each placeholder's value from `bindings`.
///
/// # Errors
/// A placeholder without a binding, a limit reached, a division by zero, a result that isn't
/// finite, or a count or size that no dice can have.
pub fn resolve<R: Rng>(
    formula: &DiceFormula,
    bindings: &PlaceholderBindings,
    rng: &mut R,
) -> Result<RollResolution, FormulaError> {
    resolve_with(formula, bindings, rng, None)
}

/// [`resolve`], taking dice from `source` while it has them.
pub(crate) fn resolve_with<'a, R: Rng>(
    formula: &DiceFormula,
    bindings: &'a PlaceholderBindings,
    rng: &'a mut R,
    source: Option<&'a mut dyn DrawSource>,
) -> Result<RollResolution, FormulaError> {
    let mut ctx = EvalCtx {
        rng,
        bindings,
        dice: Vec::new(),
        total_dice_rolled: 0,
        options: formula.options,
        source,
    };
    let result = eval_expr(&mut ctx, &formula.ast)?;
    Ok(RollResolution {
        formula: formula.source.clone(),
        dice: ctx.dice,
        kind: result.success_count.map_or(
            ResolutionKind::Total(result.value),
            ResolutionKind::SuccessCount,
        ),
    })
}

fn eval_expr<R: Rng>(ctx: &mut EvalCtx<'_, R>, expr: &Expr) -> Result<ExprValue, FormulaError> {
    match expr {
        Expr::Number(n) => ExprValue::total(*n).finite(),
        Expr::Placeholder(name) => bound(ctx.bindings, name),
        Expr::Labelled(inner, _) => eval_expr(ctx, inner),
        Expr::Neg(inner) => Ok(ExprValue::total(-eval_expr(ctx, inner)?.value)),
        Expr::BinOp(lhs, op, rhs) => {
            let l = eval_expr(ctx, lhs)?;
            let r = eval_expr(ctx, rhs)?;
            combine(&l, *op, &r)
        }
        Expr::MathFn(kind, inner) => {
            let v = eval_expr(ctx, inner)?.value;
            Ok(ExprValue::total(apply(*kind, v)))
        }
        Expr::Dice(term) => eval_dice_term(ctx, term),
        Expr::Pool(items, modifiers) => eval_pool(ctx, items, modifiers),
    }
}

fn bound(bindings: &PlaceholderBindings, name: &str) -> Result<ExprValue, FormulaError> {
    let value = bindings
        .get(name)
        .ok_or_else(|| FormulaError::MissingPlaceholder(name.to_string()))?;
    ExprValue::total(*value).finite()
}

const fn apply(kind: MathFn, v: f64) -> f64 {
    match kind {
        MathFn::Floor => v.floor(),
        MathFn::Ceil => v.ceil(),
        MathFn::Round => v.round(),
        MathFn::Abs => v.abs(),
    }
}

/// [`eval_expr`] for an expression without dice, which needs no randomness.
fn eval_diceless(expr: &Expr, bindings: &PlaceholderBindings) -> Result<ExprValue, FormulaError> {
    match expr {
        Expr::Number(n) => ExprValue::total(*n).finite(),
        Expr::Placeholder(name) => bound(bindings, name),
        Expr::Labelled(inner, _) => eval_diceless(inner, bindings),
        Expr::Neg(inner) => Ok(ExprValue::total(-eval_diceless(inner, bindings)?.value)),
        Expr::BinOp(lhs, op, rhs) => {
            let l = eval_diceless(lhs, bindings)?;
            let r = eval_diceless(rhs, bindings)?;
            combine(&l, *op, &r)
        }
        Expr::MathFn(kind, inner) => {
            let v = eval_diceless(inner, bindings)?.value;
            Ok(ExprValue::total(apply(*kind, v)))
        }
        // The parser refuses these.
        Expr::Dice(_) | Expr::Pool(..) => Err(unrollable("a modifier's number can't roll dice")),
    }
}

/// `modifiers` with every number worked out from `bindings`.
pub(crate) fn fix_modifiers(
    modifiers: &[Modifier<Amount>],
    bindings: &PlaceholderBindings,
) -> Result<Vec<Modifier>, FormulaError> {
    // The same range as for a number the parser reads.
    let number = |amount: &Amount| match amount {
        Amount::Fixed(n) => Ok(*n),
        Amount::Expr(expr) => whole(eval_diceless(expr, bindings)?.value)
            .filter(|n| u32::try_from(n.unsigned_abs()).is_ok())
            .ok_or_else(|| unrollable("a modifier's number is too large")),
    };
    let count = |amount: &Amount| match number(amount)? {
        n if n < 0 => Err(unrollable(
            "a number of dice or explosions must not be negative",
        )),
        n => Ok(n),
    };
    let condition = |condition: &Condition<Amount>| {
        Ok::<_, FormulaError>(match condition {
            Condition::Eq(n) => Condition::Eq(number(n)?),
            Condition::Gt(n) => Condition::Gt(number(n)?),
            Condition::Gte(n) => Condition::Gte(number(n)?),
            Condition::Lt(n) => Condition::Lt(number(n)?),
            Condition::Lte(n) => Condition::Lte(number(n)?),
            Condition::MaxFace => Condition::MaxFace,
            Condition::MaxFaceOrMore => Condition::MaxFaceOrMore,
            Condition::MinFace => Condition::MinFace,
        })
    };
    modifiers
        .iter()
        .map(|modifier| {
            Ok(match modifier {
                Modifier::KeepHighest(n) => Modifier::KeepHighest(count(n)?),
                Modifier::KeepLowest(n) => Modifier::KeepLowest(count(n)?),
                Modifier::DropHighest(n) => Modifier::DropHighest(count(n)?),
                Modifier::DropLowest(n) => Modifier::DropLowest(count(n)?),
                Modifier::Reroll(c) => Modifier::Reroll(condition(c)?),
                Modifier::RerollRecursive(c) => Modifier::RerollRecursive(condition(c)?),
                Modifier::Explode {
                    kind,
                    cap,
                    condition: c,
                } => Modifier::Explode {
                    kind: *kind,
                    cap: cap.as_ref().map(count).transpose()?,
                    condition: condition(c)?,
                },
                Modifier::ExplodeOnce(c) => Modifier::ExplodeOnce(condition(c)?),
                Modifier::Implode(c) => Modifier::Implode(condition(c)?),
                Modifier::Min(n) => Modifier::Min(number(n)?),
                Modifier::Max(n) => Modifier::Max(number(n)?),
                Modifier::CountSuccesses(c) => Modifier::CountSuccesses(condition(c)?),
                Modifier::ExtraSuccess(c) => Modifier::ExtraSuccess(condition(c)?),
                Modifier::CountFailures(c) => Modifier::CountFailures(condition(c)?),
                Modifier::SubtractFailureValue(c) => Modifier::SubtractFailureValue(condition(c)?),
                Modifier::Even => Modifier::Even,
                Modifier::Odd => Modifier::Odd,
                Modifier::MarginOfSuccess(n) => Modifier::MarginOfSuccess(number(n)?),
            })
        })
        .collect()
}

fn combine(l: &ExprValue, op: BinOp, r: &ExprValue) -> Result<ExprValue, FormulaError> {
    let value = match op {
        BinOp::Add => l.value + r.value,
        BinOp::Sub => l.value - r.value,
        BinOp::Mul => l.value * r.value,
        BinOp::Div if r.value == 0.0 => return Err(FormulaError::DivisionByZero),
        BinOp::Div => l.value / r.value,
    };
    // Two success counts add up. No other operator means anything for them, so the result is
    // a plain number.
    let success_count = match (op, l.success_count, r.success_count) {
        (BinOp::Add, Some(a), Some(b)) => Some(a + b),
        (BinOp::Add, a, b) => a.or(b),
        _ => None,
    };
    ExprValue {
        value,
        success_count,
    }
    .finite()
}

/// The whole number a dice count or size comes to, if it is one that fits.
fn eval_whole<R: Rng>(ctx: &mut EvalCtx<'_, R>, expr: &Expr) -> Result<Option<i64>, FormulaError> {
    Ok(whole(eval_expr(ctx, expr)?.value))
}

fn unrollable(message: &str) -> FormulaError {
    FormulaError::ParseError {
        message: message.to_string(),
        position: 0,
    }
}

fn eval_dice_term<R: Rng>(
    ctx: &mut EvalCtx<'_, R>,
    term: &DiceTerm,
) -> Result<ExprValue, FormulaError> {
    let count = match eval_expr(ctx, &term.count)?.value.round() {
        n if n < 0.0 => return Err(unrollable("dice count must not be negative")),
        n => whole(n)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(FormulaError::DiceCountExceeded)?,
    };
    let sides = match &term.sides {
        Sides::Fate => DieSides::Fate,
        Sides::Coin => DieSides::Coin,
        Sides::Faces(faces) => DieSides::Faces(faces.clone()),
        Sides::Numeric(expr) => match eval_whole(ctx, expr)?.map(u32::try_from) {
            Some(Ok(0)) => return Err(unrollable("die size must be at least 1")),
            Some(Ok(n)) if n <= ctx.options.limits.max_sides => DieSides::Numeric(n),
            _ => {
                return Err(unrollable(&format!(
                    "die size must be between 1 and {}",
                    ctx.options.limits.max_sides
                )));
            }
        },
    };

    let modifiers = &fix_modifiers(&term.modifiers, ctx.bindings)?;

    ctx.take_dice_budget(count)?;
    if let Some(source) = ctx.source.as_deref_mut() {
        source.begin_term(count, &sides)?;
    }

    let mut dice = Vec::new();
    for _ in 0..count {
        let recorded = ctx.source.as_deref_mut().and_then(DrawSource::next_die);
        dice.push(match recorded {
            Some(outcome) => outcome,
            None => roll_die(ctx, &sides, modifiers)?,
        });
    }

    let dialect = ctx.options.dialect;
    // What counting tests for each die: its rolls, or their sum.
    let mut values: Vec<Vec<i64>> = Vec::with_capacity(dice.len());
    for die in &mut dice {
        let tested = tested_values(die, modifiers, dialect);
        die.final_value = tested.iter().sum();
        values.push(tested);
    }

    let ranks: Vec<i64> = dice
        .iter()
        .map(|die| match dialect {
            Dialect::Standard => die.final_value,
            Dialect::ThunderForge => die.natural_value(),
        })
        .collect();
    let kept = kept_after(&ranks, modifiers, dialect, Ord::cmp);
    for (die, kept) in dice.iter_mut().zip(&kept) {
        die.kept = *kept;
        // A recorded die may come from a formula with other labels.
        die.label.clone_from(&term.label);
    }
    let kept_values: Vec<i64> = values
        .into_iter()
        .zip(&kept)
        .filter(|(_, kept)| **kept)
        .flat_map(|(rolls, _)| rolls)
        .collect();

    ctx.dice.extend(dice);

    let success_count = count_successes(&kept_values, modifiers, sides.range());
    Ok(ExprValue {
        value: to_f64(success_count.unwrap_or_else(|| kept_values.iter().sum())),
        success_count,
    })
}

/// Rolls one die with its whole chain of rerolls and explosions.
fn roll_die<R: Rng>(
    ctx: &mut EvalCtx<'_, R>,
    sides: &DieSides,
    modifiers: &[Modifier],
) -> Result<DieOutcome, FormulaError> {
    let faces = sides.range();
    let mut last = draw::face(sides, ctx.rng);
    let mut die = DieOutcome {
        sides: sides.clone(),
        rolls: vec![last],
        steps: Vec::new(),
        kept: true,
        final_value: last,
        label: None,
    };
    let mut iterations = 0;
    let max_chain = ctx.options.limits.max_chain;
    let mut again = |ctx: &mut EvalCtx<'_, R>, step| {
        iterations += 1;
        if iterations > max_chain {
            return Err(FormulaError::IterationCapExceeded);
        }
        ctx.take_dice_budget(1)?;
        let face = draw::face(sides, ctx.rng);
        die.rolls.push(face);
        die.steps.push(step);
        Ok(face)
    };
    // A modifier written twice with different conditions means either of them.
    let any = |roll: i64, applies: &dyn Fn(&Modifier, i64) -> bool| {
        modifiers.iter().any(|m| applies(m, roll))
    };

    if any(
        last,
        &|m, roll| matches!(m, Modifier::Reroll(c) if c.matches(roll, faces)),
    ) {
        last = again(ctx, ChainStep::Reroll)?;
    }
    while any(
        last,
        &|m, roll| matches!(m, Modifier::RerollRecursive(c) if c.matches(roll, faces)),
    ) {
        last = again(ctx, ChainStep::Reroll)?;
    }
    let settled = last;
    if any(
        last,
        &|m, roll| matches!(m, Modifier::ExplodeOnce(c) if c.matches(roll, faces)),
    ) {
        last = again(ctx, ChainStep::Explode)?;
    }
    // The parser lets only one kind of explosion into a term.
    let step = if modifiers.iter().any(|m| {
        matches!(
            m,
            Modifier::Explode {
                kind: ExplodeKind::Penetrating,
                ..
            }
        )
    }) {
        ChainStep::Penetrate
    } else {
        ChainStep::Explode
    };
    let mut exploded = 0;
    while any(last, &|m, roll| {
        matches!(m, Modifier::Explode { cap, condition, .. }
            if cap.is_none_or(|cap| exploded < cap) && condition.matches(roll, faces))
    }) {
        last = again(ctx, step)?;
        exploded += 1;
    }
    if any(
        settled,
        &|m, roll| matches!(m, Modifier::Implode(c) if c.matches(roll, faces)),
    ) {
        again(ctx, ChainStep::Implode)?;
    }
    Ok(die)
}

/// What counting tests for one die, clamped: each roll that counts, or their sum when the die
/// compounds. Either way they add up to what the die is worth. The `ThunderForge` dialect always
/// tests the sum, and clamps that.
pub(crate) fn tested_values(
    die: &DieOutcome,
    modifiers: &[Modifier],
    dialect: Dialect,
) -> Vec<i64> {
    if dialect == Dialect::ThunderForge {
        return vec![clamp(die.natural_value(), modifiers)];
    }
    let worths = die.worths(|roll| clamp(roll, modifiers));
    if compounds(modifiers) {
        vec![worths.into_iter().fold(0, i64::saturating_add)]
    } else {
        worths
    }
}

fn clamp(roll: i64, modifiers: &[Modifier]) -> i64 {
    modifiers
        .iter()
        .fold(roll, |roll, modifier| match modifier {
            Modifier::Min(n) => roll.max(*n),
            Modifier::Max(n) => roll.min(*n),
            _ => roll,
        })
}

/// Which of `ranks` are left after every keep and drop. Each acts on what the ones before it
/// left, or in the `ThunderForge` dialect on all of them. On a tie the earlier one is taken first.
fn kept_after<T>(
    ranks: &[T],
    modifiers: &[Modifier],
    dialect: Dialect,
    order: impl Fn(&T, &T) -> Ordering,
) -> Vec<bool> {
    let mut kept = vec![true; ranks.len()];
    for modifier in modifiers {
        let (Modifier::KeepHighest(n)
        | Modifier::KeepLowest(n)
        | Modifier::DropHighest(n)
        | Modifier::DropLowest(n)) = modifier
        else {
            continue;
        };
        let mut ranked: Vec<usize> = (0..ranks.len())
            .filter(|&i| kept[i] || dialect == Dialect::ThunderForge)
            .collect();
        let n = usize::try_from(*n).unwrap_or(usize::MAX).min(ranked.len());
        let highest_first = matches!(
            modifier,
            Modifier::KeepHighest(_) | Modifier::DropHighest(_)
        );
        // Stable, so a tie stays in the order rolled.
        ranked.sort_by(|&a, &b| {
            let ascending = order(&ranks[a], &ranks[b]);
            if highest_first {
                ascending.reverse()
            } else {
                ascending
            }
        });
        let dropped = if matches!(modifier, Modifier::KeepHighest(_) | Modifier::KeepLowest(_)) {
            &ranked[n..]
        } else {
            &ranked[..n]
        };
        for &i in dropped {
            kept[i] = false;
        }
    }
    kept
}

/// Successes less failures among the rolls that count, or `None` when the term doesn't count.
fn count_successes(rolls: &[i64], modifiers: &[Modifier], faces: FaceRange) -> Option<i64> {
    if !modifiers.iter().any(Modifier::counts) {
        return None;
    }
    if let Some(target) = modifiers.iter().find_map(|m| match m {
        Modifier::MarginOfSuccess(n) => Some(*n),
        _ => None,
    }) {
        return Some(rolls.iter().sum::<i64>() - target);
    }
    let score = |roll: i64| {
        let any = |applies: &dyn Fn(&Modifier) -> bool| modifiers.iter().any(applies);
        let mut score = 0;
        if any(&|m| is_success(*m, roll, faces)) {
            score += 1;
        }
        if any(&|m| is_extra(*m, roll, faces)) {
            score += 1;
        }
        if any(&|m| matches!(m, Modifier::CountFailures(c) if c.matches(roll, faces))) {
            score -= 1;
        }
        if any(&|m| matches!(m, Modifier::SubtractFailureValue(c) if c.matches(roll, faces))) {
            score -= roll;
        }
        score
    };
    Some(rolls.iter().map(|roll| score(*roll)).sum())
}

pub(crate) const fn is_success(modifier: Modifier, roll: i64, faces: FaceRange) -> bool {
    match modifier {
        Modifier::CountSuccesses(c) => c.matches(roll, faces),
        Modifier::Even => roll % 2 == 0,
        Modifier::Odd => roll % 2 != 0,
        _ => false,
    }
}

pub(crate) const fn is_extra(modifier: Modifier, roll: i64, faces: FaceRange) -> bool {
    matches!(modifier, Modifier::ExtraSuccess(c) if c.matches(roll, faces))
}

/// Keeps or drops whole items of a pool by their totals.
fn eval_pool<R: Rng>(
    ctx: &mut EvalCtx<'_, R>,
    items: &[Expr],
    modifiers: &[Modifier<Amount>],
) -> Result<ExprValue, FormulaError> {
    let modifiers = &fix_modifiers(modifiers, ctx.bindings)?;
    let mut totals = Vec::with_capacity(items.len());
    for item in items {
        totals.push(eval_expr(ctx, item)?.value);
    }
    let kept = kept_after(&totals, modifiers, ctx.options.dialect, f64::total_cmp);
    let value = totals
        .iter()
        .zip(&kept)
        .filter(|(_, kept)| **kept)
        .fold(0.0, |sum, (total, _)| sum + total);
    ExprValue::total(value).finite()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "at most 1,000 dice of 2^32 faces, far below 2^53"
)]
const fn to_f64(n: i64) -> f64 {
    n as f64
}

#[cfg(test)]
#[path = "eval_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "eval_steps_tests.rs"]
mod steps_tests;
