## Purpose
Tabletop dice notation (specs 036 to 039). `DiceFormula::parse(text)` checks a formula; `resolve(&formula, &bindings, &mut rng)` rolls it with the caller's `rand_core::Rng` and returns a `RollResolution { formula, dice, kind }`, where `kind` is `Total(f64)` or `SuccessCount(i64)` and each `DieOutcome` has `sides`, `rolls`, `steps` (`Reroll`, `Explode`, `Penetrate` or `Implode`), `kept`, `final_value`, `label`, `counted()` and `natural_value()` (the sum before `min`/`max`). Notation: `NdM`, `d%`, `d{0,0,1,2}` (listed faces), `dF`, `dc`/`dcc0`/`dcc1`, `+ - * /`, parentheses, `floor ceil round abs`, placeholders, pools `{a, b}kh1`, and modifiers `r rr x xN= xo xp xs i min max k kh kl d dh dl cs ds cf df sf even eo odd od ms`; `!`, `!p` and `!!` spell `x`, `xp` and `xs`. A modifier's number can be a dice-free formula in parentheses, `cs>=(TARGET)` or `kh(KEEP)`; bare names there are errors. `2d6[fire] + STR[slashing]` labels a dice term (after its modifiers), a number or a placeholder; labels never change the roll and are typed text, so escape them. Outside a modifier's parentheses a word starting with `d` is dice, so `+ DC` is an error; one coin is `flip` or `1dc`. Modifiers apply in a fixed order: rerolls, explosions, implosion, clamps, keep/drop, counting. An exploded die is worth the sum of its chain and each roll in it can score; `xp` takes 1 off each added roll, `xs` is counted once by its sum, and `i` takes one roll off when the first is lowest. `>` is strict. `breakdown` explains a sum, `rewrite_dice_terms` edits the dice in a formula, `replay` and `lowest_die` roll a stored roll again keeping its dice.

`DiceFormula::parse_with(text, ParseOptions { dialect, limits })` changes the rules: `Limits` lowers the caps on length, depth, sides, dice and chains, and `ParseOptions::THUNDERFORGE` reads formulas as `thunderforge-dice` did (an exploded die counts once by its sum, clamps come after keep/drop, a lone `dc` is a coin, fractions are cut) with its limits. Pass the same options to `breakdown_with`, `replay_with` and `rewrite_dice_terms_with`; the plain forms use the default.

## When not to use
- Do not use it for game rules (difficulty, degrees of success, critical hits); read them off the `RollResolution`.
- Do not roll in the browser when the result matters: the page chooses the seed. Validate and preview there, and roll on the server.
- Do not use it for probabilities; it rolls, it doesn't compute distributions.

## Features
- (default): the whole engine. Builds for wasm32.
- `wasm`: `wasm::{validate_formula, roll, replay_roll, lowest_die_js}` (`validateFormula`, `roll`, `replayRoll`, `lowestDie` in JS). The first three take an optional last argument, `"thunderforge"`, for that dialect. Re-export with `pub use mbr_dice::wasm::*;` from a small `cdylib`.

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
None needed: pass a seeded generator, such as `ChaCha20Rng::seed_from_u64(7)`. `fixtures/rolls.json` is the shared case table; `tests/wasm.rs` runs it through the wasm exports. `fixtures/thunderforge.json` has rolls recorded from `thunderforge-dice`.
