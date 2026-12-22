# Implementation Plan: a ThunderForge dialect and adjustable limits

**Spec**: [spec.md](spec.md)

All of it is in `crates/mbr-dice`, with no new dependency, feature or crate.

| Part | Change |
|---|---|
| `options.rs` | `ParseOptions { dialect, limits }`, `Dialect`, `Limits`, `ParseOptions::THUNDERFORGE` |
| `lib.rs` | `DiceFormula::parse_with`, which keeps the options with the formula, and `DieOutcome::natural_value` |
| `parser.rs`, `keywords.rs` | The dialect's reading of numbers, words, pools and clashing modifiers; the depth limit |
| `eval.rs` | The dialect's clamp, keep and count; the limits on sides, dice and extra rolls |
| `replay.rs`, `breakdown.rs`, `rewrite.rs` | `replay_with`, `breakdown_with`, `rewrite_dice_terms_with` |
| `wasm.rs` | An optional last argument, `"thunderforge"` |

## Decisions

- **Settle clashes when parsing.** Repeated and hidden modifiers are removed from the parsed term, so rolling, explaining and printing all see one meaning.
- **Branch in the evaluator only where the value differs**: what counting tests, what ranks the dice, and which dice a keep sees. Everything else is shared.
- **The formula carries its options**, so `resolve` doesn't change and a formula can't be rolled in the wrong dialect.
- **Limits only go down.** The crate's own keep every walk of the tree within the stack.
- **Fixtures are recorded rolls in a short text form**, so a difference shows up as one readable line.
