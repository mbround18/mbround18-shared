# Implementation Plan: more dice notation

**Spec**: [spec.md](spec.md) | **Research**: [research.md](research.md)

All of it is in `crates/mbr-dice`, with no new dependency, feature or crate.

| Part | Change |
|---|---|
| `parser.rs` | `%`, and `!`, `!p` and `!!` as whole tokens, so a space inside one is an error. The list of faces, and the checks on what combines |
| `keywords.rs` | `xp`, `xs`, `ds`, `i`. A test checks that every run of three older keywords still splits as it did |
| `ast.rs` | `ExplodeKind` on `Explode`; `Implode`, `ExtraSuccess`; conditions for "lowest face" and "highest face or more" |
| `lib.rs` | `DieSides::Faces(Vec<i64>)`, `ChainStep::{Penetrate, Implode}`. `DieOutcome::worths` turns the recorded faces into values |
| `eval.rs` | The implosion stage, and `tested_values`: each roll, or the sum of a compounding die |
| `breakdown.rs`, `replay.rs`, `rewrite.rs`, `draw.rs` | The new sides, steps and modifiers |

## Decisions

- **Natural faces are stored, not values.** The step says what a roll is worth, so a replay can check each face and works out the same value.
- **`DieSides` is no longer `Copy`.** It holds the faces, so a stored roll stands alone. No release has had the type, so 036 and 037 should ship together.
- **At most 100 listed faces.** Every die in a result carries its list, and a roll can have 1,000 dice.
- **A bare counting condition on a compounding die is changed while parsing**, so evaluation and explanation share one meaning.
