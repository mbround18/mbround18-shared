# Implementation Plan: placeholders in modifiers, and labels

**Spec**: [spec.md](spec.md)

All of it is in `crates/mbr-dice`, with no new dependency, feature or crate.

| Part | Change |
|---|---|
| `ast.rs` | `Modifier<N>` and `Condition<N>`: parsed ones hold an `Amount` (a number or an expression), rolled ones an `i64`. `DiceTerm::label`, `Expr::Labelled` |
| `parser.rs` | `[...]` as one token; `(` after a modifier; `MAX_LABEL_LEN` |
| `eval.rs` | `fix_modifiers` turns a term's modifiers into numbers before it rolls. Labels are set from the formula |
| `lib.rs`, `breakdown.rs`, `rewrite.rs` | A `label` on `DieOutcome`, `Addend` and `TermView` |

## Decisions

- **Fix the numbers first, then roll.** Everything after `fix_modifiers` works on plain numbers, so the roller, clamps and counting don't change, and a missing placeholder never leaves half a roll.
- **No dice inside a modifier.** They would need a place in the result's order of dice, which replay and explanation rely on.
- **A label is left out of the JSON when there is none**, so rolls without labels are stored as before.
- **Labels come from the formula on replay**, so a stored die can't bring its own.
