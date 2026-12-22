//! Changes a formula's dice terms, and prints a formula back out.
//!
//! An edit sees each dice term in order and may change its count and add modifiers, so advantage
//! never has to be built by editing text. The printed order of modifiers is fixed, and means the
//! same as any other: the evaluator applies each kind at its own stage.

use std::fmt::Write as _;

use crate::ast::{Amount, BinOp, Condition, DiceTerm, ExplodeKind, Expr, MathFn, Modifier, Sides};
use crate::error::FormulaError;
use crate::parser::whole;
use crate::{DiceFormula, ParseOptions};

/// What an edit sees of one dice term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermView {
    /// The term's place among the formula's dice terms, from 0, left to right.
    pub index: usize,
    /// The number of dice, when it is written as a number.
    pub count: Option<u32>,
    /// The die's faces, when it is a numeric die written as a number.
    pub sides: Option<u32>,
    /// Whether it already keeps or drops.
    pub keeps: bool,
    /// Whether it already rerolls.
    pub rerolls: bool,
    /// Whether it already has a `min` or `max`.
    pub clamps: bool,
    /// Its label.
    pub label: Option<String>,
}

/// A modifier an edit may add to a term.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddModifier {
    /// `kh`: keep this many of the highest dice.
    KeepHighest(u32),
    /// `kl`: keep this many of the lowest dice.
    KeepLowest(u32),
    /// `r`: reroll a die once if it shows this face.
    RerollOnceEq(i64),
    /// `min`: count a lower roll as this.
    Min(i64),
}

/// What to change about one term.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TermEdit {
    /// A new number of dice, or `None` to keep the count.
    pub count: Option<u32>,
    /// Modifiers to add to those it has.
    pub add: Vec<AddModifier>,
}

/// Rewrites `formula`'s dice terms with `edit`.
///
/// When `edit` answers `None` for every term the formula comes back unchanged. Otherwise the
/// whole formula is printed again.
///
/// # Errors
/// [`FormulaError::ParseError`] when `formula` doesn't parse, or the rewritten one wouldn't.
pub fn rewrite_dice_terms(
    formula: &str,
    edit: impl FnMut(&TermView) -> Option<TermEdit>,
) -> Result<String, FormulaError> {
    rewrite_dice_terms_with(formula, edit, ParseOptions::default())
}

/// [`rewrite_dice_terms`], reading `formula` with other options. The result is to be read with
/// the same ones.
///
/// # Errors
/// As for [`rewrite_dice_terms`].
pub fn rewrite_dice_terms_with(
    formula: &str,
    mut edit: impl FnMut(&TermView) -> Option<TermEdit>,
    options: ParseOptions,
) -> Result<String, FormulaError> {
    let mut ast = DiceFormula::parse_with(formula, options)?.ast;
    let mut index = 0;
    let mut changed = false;
    visit_terms(&mut ast, &mut |term| {
        let view = view_of(term, index);
        index += 1;
        if let Some(change) = edit(&view) {
            changed = true;
            apply(term, change);
        }
    });
    if changed {
        let printed = print_expr(&ast);
        // An edit can ask for a number, or reach a length, that no formula may have.
        DiceFormula::parse_with(&printed, options)?;
        Ok(printed)
    } else {
        Ok(formula.to_string())
    }
}

fn visit_terms(expr: &mut Expr, f: &mut impl FnMut(&mut DiceTerm)) {
    match expr {
        Expr::Number(_) | Expr::Placeholder(_) | Expr::Labelled(..) => {}
        Expr::Dice(term) => {
            f(term);
            visit_terms(&mut term.count, f);
            if let Sides::Numeric(sides) = &mut term.sides {
                visit_terms(sides, f);
            }
        }
        Expr::Pool(items, _) => items.iter_mut().for_each(|item| visit_terms(item, f)),
        Expr::Neg(inner) | Expr::MathFn(_, inner) => visit_terms(inner, f),
        Expr::BinOp(lhs, _, rhs) => {
            visit_terms(lhs, f);
            visit_terms(rhs, f);
        }
    }
}

fn literal(expr: &Expr) -> Option<u32> {
    match expr {
        Expr::Number(n) if n.fract() == 0.0 => u32::try_from(whole(*n)?).ok(),
        _ => None,
    }
}

fn view_of(term: &DiceTerm, index: usize) -> TermView {
    let has = |f: fn(&Modifier<Amount>) -> bool| term.modifiers.iter().any(f);
    TermView {
        index,
        count: literal(&term.count),
        sides: match &term.sides {
            Sides::Numeric(expr) => literal(expr),
            Sides::Fate | Sides::Coin | Sides::Faces(_) => None,
        },
        keeps: has(|m| family(m) == 2),
        rerolls: has(|m| family(m) == 0),
        clamps: has(|m| family(m) == 3),
        label: term.label.clone(),
    }
}

fn apply(term: &mut DiceTerm, change: TermEdit) {
    if let Some(count) = change.count {
        *term.count = Expr::Number(f64::from(count));
    }
    term.modifiers
        .extend(change.add.into_iter().map(|add| match add {
            AddModifier::KeepHighest(n) => Modifier::KeepHighest(Amount::Fixed(n.into())),
            AddModifier::KeepLowest(n) => Modifier::KeepLowest(Amount::Fixed(n.into())),
            AddModifier::RerollOnceEq(n) => Modifier::Reroll(Condition::Eq(Amount::Fixed(n))),
            AddModifier::Min(n) => Modifier::Min(Amount::Fixed(n)),
        }));
    // A stable sort, so modifiers of one family keep their order.
    term.modifiers.sort_by_key(family);
}

/// The canonical print order: rerolls, explosions, keep and drop, clamps,
/// counting.
const fn family<N>(modifier: &Modifier<N>) -> u8 {
    match modifier {
        Modifier::Reroll(_) | Modifier::RerollRecursive(_) => 0,
        Modifier::Explode { .. } | Modifier::ExplodeOnce(_) | Modifier::Implode(_) => 1,
        Modifier::KeepHighest(_)
        | Modifier::KeepLowest(_)
        | Modifier::DropHighest(_)
        | Modifier::DropLowest(_) => 2,
        Modifier::Min(_) | Modifier::Max(_) => 3,
        Modifier::CountSuccesses(_)
        | Modifier::ExtraSuccess(_)
        | Modifier::CountFailures(_)
        | Modifier::SubtractFailureValue(_)
        | Modifier::Even
        | Modifier::Odd
        | Modifier::MarginOfSuccess(_) => 4,
    }
}

/// Print a parsed formula so that parsing the text gives the same tree.
pub(crate) fn print_expr(expr: &Expr) -> String {
    let mut out = String::new();
    write_expr(&mut out, expr);
    out
}

const fn precedence(expr: &Expr) -> u8 {
    match expr {
        Expr::BinOp(_, BinOp::Add | BinOp::Sub, _) => 1,
        Expr::BinOp(_, BinOp::Mul | BinOp::Div, _) => 2,
        _ => 3,
    }
}

fn write_wrapped(out: &mut String, expr: &Expr, wrap: bool) {
    if wrap {
        out.push('(');
        write_expr(out, expr);
        out.push(')');
    } else {
        write_expr(out, expr);
    }
}

fn write_expr(out: &mut String, expr: &Expr) {
    match expr {
        Expr::Number(n) => write_number(out, *n),
        Expr::Placeholder(name) => out.push_str(name),
        Expr::Labelled(inner, label) => {
            write_expr(out, inner);
            write_label(out, label);
        }
        Expr::Dice(term) => write_term(out, term),
        Expr::Pool(items, modifiers) => {
            out.push('{');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_expr(out, item);
            }
            out.push('}');
            write_modifiers(out, modifiers);
        }
        Expr::Neg(inner) => {
            out.push('-');
            write_wrapped(out, inner, precedence(inner) < 3);
        }
        Expr::BinOp(lhs, op, rhs) => {
            let mine = precedence(expr);
            write_wrapped(out, lhs, precedence(lhs) < mine);
            out.push_str(match op {
                BinOp::Add => " + ",
                BinOp::Sub => " - ",
                BinOp::Mul => " * ",
                BinOp::Div => " / ",
            });
            // Left-associative: an equal-precedence right side needs parens.
            write_wrapped(out, rhs, precedence(rhs) <= mine);
        }
        Expr::MathFn(kind, inner) => {
            out.push_str(match kind {
                MathFn::Floor => "floor(",
                MathFn::Ceil => "ceil(",
                MathFn::Round => "round(",
                MathFn::Abs => "abs(",
            });
            write_expr(out, inner);
            out.push(')');
        }
    }
}

fn write_number(out: &mut String, n: f64) {
    // Never in exponent form, which the parser wouldn't read. Writing to a string can't fail.
    let _ = write!(out, "{n}");
}

/// A count or a size: a bare number, or anything else in parentheses.
fn write_operand(out: &mut String, expr: &Expr) {
    let bare = matches!(expr, Expr::Number(n) if *n >= 0.0);
    write_wrapped(out, expr, !bare);
}

fn write_term(out: &mut String, term: &DiceTerm) {
    write_operand(out, &term.count);
    out.push('d');
    // `F` and `c` are letters, so a modifier straight after one would be
    // read as part of the same word.
    let mut ends_in_letter = true;
    match &term.sides {
        Sides::Fate => out.push('F'),
        Sides::Coin => out.push('c'),
        Sides::Numeric(sides) => {
            write_operand(out, sides);
            ends_in_letter = false;
        }
        Sides::Faces(faces) => {
            out.push('{');
            for (i, face) in faces.iter().enumerate() {
                let comma = if i > 0 { ", " } else { "" };
                let _ = write!(out, "{comma}{face}");
            }
            out.push('}');
            ends_in_letter = false;
        }
    }
    if ends_in_letter && !term.modifiers.is_empty() {
        out.push(' ');
    }
    write_modifiers(out, &term.modifiers);
    if let Some(label) = &term.label {
        write_label(out, label);
    }
}

fn write_label(out: &mut String, label: &str) {
    let _ = write!(out, "[{label}]");
}

fn write_amount(out: &mut String, amount: &Amount) {
    match amount {
        Amount::Fixed(n) => {
            let _ = write!(out, "{n}");
        }
        Amount::Expr(expr) => write_wrapped(out, expr, true),
    }
}

fn write_modifiers(out: &mut String, modifiers: &[Modifier<Amount>]) {
    for (i, modifier) in modifiers.iter().enumerate() {
        // A modifier that ends in a letter (`x`, `eo`) would run into the
        // next one's keyword.
        if i > 0 && out.ends_with(|c: char| c.is_ascii_alphabetic()) {
            out.push(' ');
        }
        write_modifier(out, modifier);
    }
}

fn write_modifier(out: &mut String, modifier: &Modifier<Amount>) {
    let (keyword, number, condition) = match modifier {
        Modifier::KeepHighest(n) => ("kh", Some(n), None),
        Modifier::KeepLowest(n) => ("kl", Some(n), None),
        Modifier::DropHighest(n) => ("dh", Some(n), None),
        Modifier::DropLowest(n) => ("dl", Some(n), None),
        Modifier::Reroll(c) => ("r", None, Some(c)),
        Modifier::RerollRecursive(c) => ("rr", None, Some(c)),
        Modifier::Explode {
            kind,
            cap,
            condition,
        } => {
            let keyword = match kind {
                ExplodeKind::Plain => "x",
                ExplodeKind::Penetrating => "xp",
                ExplodeKind::Compounding => "xs",
            };
            (keyword, cap.as_ref(), Some(condition))
        }
        Modifier::ExplodeOnce(c) => ("xo", None, Some(c)),
        Modifier::Implode(c) => ("i", None, Some(c)),
        Modifier::Min(n) => ("min", Some(n), None),
        Modifier::Max(n) => ("max", Some(n), None),
        Modifier::CountSuccesses(c) => ("cs", None, Some(c)),
        Modifier::ExtraSuccess(c) => ("ds", None, Some(c)),
        Modifier::CountFailures(c) => ("cf", None, Some(c)),
        Modifier::SubtractFailureValue(c) => ("sf", None, Some(c)),
        Modifier::Even => ("eo", None, None),
        Modifier::Odd => ("od", None, None),
        Modifier::MarginOfSuccess(n) => ("ms", Some(n), None),
    };
    out.push_str(keyword);
    if let Some(n) = number {
        write_amount(out, n);
    }
    let (op, n) = match condition {
        None | Some(Condition::MaxFace | Condition::MaxFaceOrMore | Condition::MinFace) => return,
        // `x3=6` and `=-1` need the sign that `x6` can go without.
        Some(Condition::Eq(n)) if number.is_none() && !matches!(n, Amount::Fixed(..0)) => ("", n),
        Some(Condition::Eq(n)) => ("=", n),
        Some(Condition::Gt(n)) => (">", n),
        Some(Condition::Gte(n)) => (">=", n),
        Some(Condition::Lt(n)) => ("<", n),
        Some(Condition::Lte(n)) => ("<=", n),
    };
    out.push_str(op);
    write_amount(out, n);
}

#[cfg(test)]
#[path = "rewrite_tests.rs"]
mod tests;
