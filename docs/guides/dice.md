# Dice notation (`mbr-dice`)

`mbr-dice` turns text such as `4d6kh3 + STAT` into a roll. You supply the randomness; it gives back every die, why each extra roll was made, and the result.

```rust
use mbr_dice::{DiceFormula, PlaceholderBindings, resolve};
use rand_chacha::ChaCha20Rng;

let formula = DiceFormula::parse("4d6kh3 + STAT")?;
let bindings = PlaceholderBindings::from([("STAT".to_string(), 2.0)]);
let mut rng: ChaCha20Rng = rand::make_rng();
let roll = resolve(&formula, &bindings, &mut rng)?;
```

Check a formula with `DiceFormula::parse` when it is saved, not when it is rolled. The error has a message and a byte position to show beside the input.

## Formulas

| Write | For |
|---|---|
| `2d6`, `d20` | Dice; one if there is no count |
| `(1d4)d(2d6)`, `(POOL)d10` | A count or size that is itself a formula |
| `4dF` | Fate dice: -1, 0 or 1 |
| `3dc` | Coins: 0 or 1 |
| `3dcc1`, `3dcc0` | Coins, counting the heads (1) or the tails (0) |
| `+ - * /`, `( )` | Arithmetic, with the usual precedence |
| `floor( )`, `ceil( )`, `round( )`, `abs( )` | Rounding and absolute value |
| `STAT` | A placeholder: letters and `_`, with its value in the bindings |
| `{2d8, 3d6}kh1` | A pool: keep or drop whole items by their totals |

A placeholder can't start with `d`. A placeholder without a value is an error, never 0.

## Modifiers

Modifiers follow the size and can be joined: `6d10x10cs>=8`.

| Write | Does |
|---|---|
| `r<3` | Reroll once and use the new roll, even if it is worse |
| `rr<3` | Reroll for as long as it matches |
| `x`, `x>=5` | Explode: roll again and add it, for as long as the last roll matches |
| `x2=6` | Explode at most twice |
| `xo`, `xo>=5` | Explode at most once |
| `min2`, `max5` | Count a lower (higher) roll as this |
| `kh3` or `k3`, `kl1` | Keep the highest or lowest dice |
| `dl1` or `d1`, `dh1` | Drop the lowest or highest dice |
| `cs>=8` | Count successes instead of adding up |
| `cf=1` or `df=1` | Take one from the successes for each match |
| `sf=1` | Take the value of each match from the successes |
| `even` or `eo`, `odd` or `od` | Count even or odd rolls |
| `ms15` | The total less 15 |

A condition is `=`, `<`, `<=`, `>` or `>=` and a whole number. `x6` means `x=6`, and `x` or `cs` alone means the highest face. `>` is strict: `x>5` on a d6 is only a 6. After `x`, a number followed by a comparison is a limit: `x2=6` is "at most twice, on a 6".

Writing a condition modifier twice means "either". Several keeps and drops each act on what the ones before them left. `ms` can't be combined with other counting. Pools only keep and drop.

### The order they apply in

The order is fixed, however the modifiers are written:

1. Rerolls: `r`, then `rr`.
2. Explosions: `xo`, then `x`.
3. `min` and `max`, on each roll.
4. Keep and drop. A die ranks by its whole chain, so an exploded die is one die worth the sum.
5. Counting. Each roll in a chain is tested, so one exploded die can score more than once.

For example, `1d6x` rolling 6, 6, 2 is one die worth 14. `1d6xcs>=5` with the same rolls is 2 successes.

### Common shapes

| To roll | Write |
|---|---|
| The best three of four dice | `4d6kh3` |
| Two dice, take the better, plus a bonus | `2d20kh1 + BONUS` |
| The better of two exploding dice of different sizes | `{1d8x, 1d6x}kh1` |
| The best two of a mixed pool | `{1d6, 1d8, 1d10}kh2` |
| Successes on 8 and up, where a 10 rolls again | `(POOL)d10x10cs>=8` |
| The same, where 9 and 10 roll again | `(POOL)d10x>=9cs>=8` |
| Successes, with each 1 cancelling one | `6d10cs>=7cf=1` |
| Successes on dice of different sizes | `1d8cs>=6 + 1d10cs>=6` |
| Fate dice plus a rating | `4dF + SKILL` |
| Two digits read from two dice, 11 to 66 | `1d6 * 10 + 1d6` |
| Percentile dice | `1d100` |
| Never less than 10 on the die | `1d20min10 + BONUS` |

## Limits

Formulas can come from anyone. Going over a limit is an error, never a shorter roll.

| Limit | Value |
|---|---|
| `MAX_FORMULA_LEN` | 1,000 bytes |
| `MAX_NESTING` | 64 levels |
| `MAX_TOTAL_DICE` | 1,000 dice in one roll, rerolls and explosions included |
| `MAX_ITERATIONS_PER_DIE` | 100 extra rolls for one die, which stops `1d6x>=1` |

## Results

`RollResolution` holds the formula, the dice and a `ResolutionKind`: a `Total` or a `SuccessCount`. A `DieOutcome` has every roll it made, the reason for each extra one, whether it was kept and what it is worth; `counted()` gives the rolls that count.

- `breakdown` explains a roll part by part. It answers `None` when the formula isn't a plain sum of dice and constants.
- `rewrite_dice_terms` changes the dice in a formula, such as adding a die and keeping the highest.
- `replay` rolls a stored roll again and keeps its dice. Give it a reshaped formula, or `ReplayEdit::RerollDie` to roll one die again; `lowest_die` finds the one to change.

A resolution can be stored as JSON. It doesn't hold the values its placeholders had, so store the bindings beside it if you want to replay it. A replay uses the current rules and refuses dice that don't fit the formula.

## In the browser

The `wasm` feature exports `validateFormula`, `roll`, `replayRoll` and `lowestDie`. wasm-bindgen builds from a `cdylib`, so make a small crate for it:

```rust
pub use mbr_dice::wasm::*;
```

`roll` takes its seed from the page, so anyone can choose the result. Use it for previews; a roll that matters belongs on the server.

## Tests

Use a seeded generator, such as `ChaCha20Rng::seed_from_u64(7)`, and check the result. `crates/mbr-dice/fixtures/rolls.json` has formulas with seeds and their results; the native and WebAssembly tests both read it.

## Coming from another engine

### `thunderforge-dice`

Change the dependency and the imports; the names and signatures are the same, and stored rolls still load. These results differ:

- An exploded die is worth its whole chain, not its last roll.
- `min` and `max` act on each roll, before keep and drop.
- `cs`, `cf`, `even` and `odd` combine, where one used to hide the others.
- Several keeps and drops each act on what is left.
- `ms` with other counting, a fractional modifier number, and a pool modifier other than keep or drop are errors.
- The limits on length and nesting are new.

### `bubbles-game-system`

`RollSpec::parse` and `evaluate` become `DiceFormula::parse` and `resolve`. Every die with its history is still there, in `DieOutcome`. These results differ:

- A die ranks for keep and drop by its whole chain, not its last roll.
- A chain that reaches the limit is an error, not a cut-off roll.
- Rerolls and explosions run in the fixed order above, not as written.
- `sf` takes from the successes, not from the sum. `cf` takes one from the successes, where it was a separate tally.
- A bonus is added to a success count or margin, where it used to be ignored.
- `4dc` is a total. Write `4dcc1` for heads as a success count; the number is the same.
- There is one result, a total or a success count, instead of `sum`, `successes`, `failures` and `margin` side by side. Work the others out from the dice.
