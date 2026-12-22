## Purpose
Tabletop dice notation (spec 036). `DiceFormula::parse(text)` checks a formula; `resolve(&formula, &bindings, &mut rng)` rolls it with the caller's `rand_core::Rng` and returns a `RollResolution { formula, dice, kind }`, where `kind` is `Total(f64)` or `SuccessCount(i64)` and each `DieOutcome` has `sides`, `rolls`, `steps` (`Reroll` or `Explode`), `kept`, `final_value` and `counted()`. Notation: `NdM`, `dF`, `dc`/`dcc0`/`dcc1`, `+ - * /`, parentheses, `floor ceil round abs`, placeholders, pools `{a, b}kh1`, and modifiers `r rr x xN= xo min max k kh kl d dh dl cs cf df sf even eo odd od ms`. Modifiers apply in a fixed order: rerolls, explosions, clamps, keep/drop, counting. An exploded die is worth the sum of its chain and each roll in it can score. `breakdown` explains a sum, `rewrite_dice_terms` edits the dice in a formula, `replay` and `lowest_die` roll a stored roll again keeping its dice.

## When not to use
- Do not use it for game rules (difficulty, degrees of success, critical hits); read them off the `RollResolution`.
- Do not roll in the browser when the result matters: the page chooses the seed. Validate and preview there, and roll on the server.
- Do not use it for probabilities; it rolls, it doesn't compute distributions.

## Features
- (default): the whole engine. Builds for wasm32.
- `wasm`: `wasm::{validate_formula, roll, replay_roll, lowest_die_js}` (`validateFormula`, `roll`, `replayRoll`, `lowestDie` in JS). Re-export with `pub use mbr_dice::wasm::*;` from a small `cdylib`.

## Environment
None.

## Wiring example
```rust
use mbr_dice::{DiceFormula, PlaceholderBindings, ResolutionKind, resolve};

let formula = DiceFormula::parse(&input)?; // the error has a message and a byte position
let bindings = PlaceholderBindings::from([("STAT".to_string(), 2.0)]);
let roll = resolve(&formula, &bindings, &mut rng)?;
match roll.kind {
    ResolutionKind::Total(total) => show(total, &roll.dice),
    ResolutionKind::SuccessCount(count) => show_successes(count, &roll.dice),
}
```

## Test adapter
None needed: pass a seeded generator, such as `ChaCha20Rng::seed_from_u64(7)`. `fixtures/rolls.json` is the shared case table; `tests/wasm.rs` runs it through the wasm exports.
