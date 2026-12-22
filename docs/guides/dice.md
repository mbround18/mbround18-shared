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
| `d%`, `2d%` | The same as `d100`, `2d100` |
| `2d{0,0,1,1,2,3}` | Dice with these faces: up to 100 whole numbers, negative ones included. A repeated face is likelier |
| `4dF` | Fate dice: -1, 0 or 1 |
| `3dc`, `flip` | Coins: 0 or 1. `flip` is `1dc`; `dc` alone is an error |
| `3dcc1`, `3dcc0` | Coins, counting the heads (1) or the tails (0) |
| `+ - * /`, `( )` | Arithmetic, with the usual precedence |
| `floor( )`, `ceil( )`, `round( )`, `abs( )` | Rounding and absolute value |
| `STAT` | A placeholder: letters and `_`, with its value in the bindings |
| `{2d8, 3d6}kh1` | A pool: keep or drop whole items by their totals |

A placeholder without a value is an error, never 0. Its name can't start with `d`, which begins dice: `1d20 + DEX` and `1d20 + DC` are errors. It can't be `flip`, `floor`, `ceil`, `round` or `abs` either. Inside a modifier's parentheses any name works.

### Labels

Text in square brackets names a part of the roll: `2d6[fire] + 1d8[cold] + STR[slashing]`. A label goes after a dice term and its modifiers, or after a number or placeholder, one to each. It never changes the roll. Every die of the term has it in `DieOutcome::label`, dropped dice too, and `breakdown` gives it for each part.

Spaces around the text are removed. An empty label, one longer than `MAX_LABEL_LEN`, or one with square brackets or control characters is an error. So is a label anywhere else, such as `(2d6 + 1)[fire]` or `2d6[fire]kh1`.

A label is text someone typed. Escape it when you show it.

## Modifiers

Modifiers follow the size and can be joined: `6d10x10cs>=8`.

| Write | Does |
|---|---|
| `r<3` | Reroll once and use the new roll, even if it is worse |
| `rr<3` | Reroll for as long as it matches |
| `x`, `x>=5` | Explode: roll again and add it, for as long as the last roll matches |
| `x2=6` | Explode at most twice |
| `xo`, `xo>=5` | Explode at most once |
| `xp`, `xp2=6` | Explode, and take 1 off each added roll |
| `xs`, `xs>=5` | Explode, and count the die once, by its sum |
| `!`, `!p`, `!!` | Other spellings of `x`, `xp` and `xs` |
| `i`, `i<3` | Implode: if the first roll matches, roll once more and take it off |
| `min2`, `max5` | Count a lower (higher) roll as this |
| `kh3` or `k3`, `kl1` | Keep the highest or lowest dice |
| `dl1` or `d1`, `dh1` | Drop the lowest or highest dice |
| `cs>=8` | Count successes instead of adding up |
| `ds`, `ds>=9` | One more success for each match, whether or not `cs` matches too |
| `cf=1` or `df=1` | Take one from the successes for each match |
| `sf=1` | Take the value of each match from the successes |
| `even` or `eo`, `odd` or `od` | Count even or odd rolls |
| `ms15` | The total less 15 |

A condition is `=`, `<`, `<=`, `>` or `>=` and a whole number. `x6` means `x=6`, and a modifier alone means the highest face, or the lowest for `i`. `>` is strict, where some tools read it as "or more": `x>5` and `!>5` on a d6 are only a 6. After `x`, a number followed by a comparison is a limit: `x2=6` is "at most twice, on a 6".

Any of these numbers can be a formula in parentheses: `(POOL)d10cs>=(TARGET)`, `4d6kh(KEEP)`, `1d20ms(DC + 2)`, `1d6x(TIMES)=6`. It can use placeholders, arithmetic and the rounding functions, but not dice. It is worked out once, before the dice roll, and rounded to a whole number. A number of dice or a limit below 0 is an error. `x(N)` explodes on N; `x(N)=6` explodes at most N times.

Writing a condition modifier twice means "either". Several keeps and drops each act on what the ones before them left.

These are errors:

- `ms` with other counting.
- `xp` or `xs` with each other, `x` or `xo`.
- `i` with counting, unless it is `ms` or the die has `xs`: a roll taken off can't be tested by itself.
- Any modifier on a pool except keep and drop.
- A placeholder without parentheses, as in `cs>=TARGET`.
- A space inside `!p` or `!!`, or an expression or placeholder inside `d{ }` or after `dcc`.

`!=` isn't "not equal": `1d6!=6` explodes on a 6.

### The order they apply in

The order is fixed, however the modifiers are written:

1. Rerolls: `r`, then `rr`.
2. Explosions: `xo`, then `x`; or `xp` or `xs`. The face rolled decides whether to go on, even when `xp` makes it worth less.
3. Implosion. Only the first roll, after rerolls, can implode, and the roll taken off ends it.
4. The 1 that `xp` takes off each added roll.
5. `min` and `max`, on each roll.
6. Keep and drop. A die ranks by its whole chain, so an exploded die is one die worth the sum, kept or dropped whole.
7. Counting. Each roll in a chain is tested, so one exploded die can score more than once. With `xs` the sum is tested once, and a modifier alone means the highest face or more.

For example, `1d6x` rolling 6, 6, 2 is one die worth 14. `1d6xcs>=5` with the same rolls is 2 successes, `1d6xscs>=5` is 1, and `1d6xp` is worth 6 + 5 + 1 = 12. `1d10i1` rolling 1, 7 is worth -6.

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
| Successes, where a 10 is worth two | `(POOL)d10cs>=7ds10` |
| Fate dice plus a rating | `4dF + SKILL` |
| Two digits read from two dice, 11 to 66 | `1d6 * 10 + 1d6` |
| Percentile dice | `1d%` |
| Dice with blank and repeated faces | `3d{0,0,1,1,2,3}` |
| An exploding die that loses 1 on each extra roll | `1d6xp + BONUS` |
| One success for each die that explodes past 8 | `(POOL)d6xscs>=8` |
| One extra roll added on a 10, or taken off on a 1 | `1d10xoi1 + SKILL` |
| Never less than 10 on the die | `1d20min10 + BONUS` |
| How far a check beats its target | `1d20ms(DC)[to hit]` |
| Damage of two types | `2d6[fire] + 1d8[cold]` |

## Limits

Formulas can come from anyone. Going over a limit is an error, never a shorter roll.

| Limit | Value |
|---|---|
| `MAX_FORMULA_LEN` | 1,000 bytes |
| `MAX_NESTING` | 64 levels |
| `MAX_LISTED_FACES` | 100 faces in one `d{ }` |
| `MAX_LABEL_LEN` | 64 bytes in one label |
| `MAX_TOTAL_DICE` | 1,000 dice in one roll, every extra roll included |
| `MAX_ITERATIONS_PER_DIE` | 100 extra rolls for one die, which stops `1d6x>=1` |

To set lower ones, pass `ParseOptions` with your own `Limits` to `DiceFormula::parse_with`. `max_sides` caps a die's size. `max_depth` caps how deep a formula goes, counting each operator in `1+1+1` as a level. A limit above the crate's own has no effect.

## Results

`RollResolution` holds the formula, the dice and a `ResolutionKind`: a `Total` or a `SuccessCount`. A `DieOutcome` has the face of every roll it made, the reason for each extra one, whether it was kept, what it is worth and its label; `counted()` gives the rolls that count, and `natural_value()` is what the die came to before `min` and `max`. The reasons are `Reroll`, `Explode`, `Penetrate` (worth the face less 1) and `Implode` (taken off).

- `breakdown` explains a roll part by part. It answers `None` when the formula isn't a plain sum of dice and constants.
- `rewrite_dice_terms` changes the dice in a formula, such as adding a die and keeping the highest. It prints `!`, `!p`, `!!`, `d%` and `flip` as `x`, `xp`, `xs`, `d100` and `1dc`.
- `replay` rolls a stored roll again and keeps its dice. Give it a reshaped formula, or `ReplayEdit::RerollDie` to roll one die again; `lowest_die` finds the one to change.

A resolution can be stored as JSON. It doesn't hold the values its placeholders had, so store the bindings beside it if you want to replay it. A replay takes labels and numbers from the formula and bindings you give it. It uses the current rules and refuses dice that don't fit the formula.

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

Read its formulas in the ThunderForge dialect. Each one means what it did, so stored formulas need no rewriting, and the same seed rolls the same dice:

```rust
use mbr_dice::{DiceFormula, ParseOptions};

let formula = DiceFormula::parse_with("6d6xcs>=5", ParseOptions::THUNDERFORGE)?;
```

`ParseOptions::THUNDERFORGE` also sets ThunderForge's limits: 1,000 characters, 32 levels, 10,000 sides, 1,000 dice and 100 extra rolls for a die. `resolve` uses the options the formula was read with. Functions that take the formula as text have a form that takes the options: `breakdown_with`, `replay_with` and `rewrite_dice_terms_with`. Use the same options for a roll every time. In the browser, pass `"thunderforge"` as the last argument of `validateFormula`, `roll` and `replayRoll`.

Stored rolls load as they are, including older ones without `steps`.

`crates/mbr-dice/tests/thunderforge.rs` checks the dialect against rolls recorded from ThunderForge at `4cfbf6f0`. It differs in these ways:

- This crate's newer notation works too: `!`, `xp`, `d%`, `[fire]` and the rest. `flip` is a coin, not a placeholder.
- A modifier's number can't be over 4,294,967,295.
- When a die has the same counting modifier twice, as in `6d6cs3cs5`, both engines count the first. ThunderForge's `breakdown` marked dice by the last; here it marks them by the first too.

In code, in either dialect:

- `FormulaTooLong`, `NestedTooDeeply` and `DieTooLarge` are a `ParseError` here. `FormulaError` is `#[non_exhaustive]`, so a `match` needs a wildcard arm.
- `check_formula_length` is gone; parsing checks the length.
- `DieOutcome`, `Addend` and `TermView` have a new `label` field. `DieSides` adds `Faces`, so it is no longer `Copy`, and `ChainStep` adds `Penetrate` and `Implode`.

#### Moving to the default notation

The dialect is there so you don't have to do this. Rewrite these formulas, stored ones included. The first group still parses, but gives a different result:

| ThunderForge | Here | Why |
|---|---|---|
| `6d6xcs>=5` | `6d6xscs>=5` | After `x`, counting tests each roll. `xs` tests the sum once, as ThunderForge does. `cf`, `sf`, `eo` and `od` need it too |
| `6d6xcs` | `6d6xscs=6` | After `xs`, a bare `cs` means the highest face or more, so name the face |
| `6d6xocs>=5` | `6d6xs1=6cs>=5` | `xo` and `xs` can't be joined; `xs1=6` explodes at most once, on a 6 |

These are now errors:

| ThunderForge | Here |
|---|---|
| `dc`, `1d20 + dc` | `1dc` or `flip` |
| `ms` with other counting, as in `6d6cs>=4ms2` | `6d6ms2`: the counting was ignored |
| A fractional modifier number, as in `4d6x5.5` | A whole number |
| Counting, `min` or any other modifier on a pool, except keep and drop | Put it on the dice inside the pool |

These have no direct rewrite:

- `min` and `max` act on each roll of an exploded die, not on its sum, and before keep and drop, not after.
- `cs`, `eo` and `od` combine, where one used to hide the others.
- A condition modifier written twice, such as `r=1r=2`, means "either", where only one counted.
- Several keeps and drops each act on what is left, where each used to act on all the dice.

The default limits are higher too: any die size up to `u32::MAX`, and 64 levels.

### `bubbles-game-system`

`RollSpec::parse` and `evaluate` become `DiceFormula::parse` and `resolve`. Every die with its history is still there, in `DieOutcome`. These results differ:

- A die ranks for keep and drop by its whole chain, not its last roll.
- A chain that reaches the limit is an error, not a cut-off roll.
- Rerolls and explosions run in the fixed order above, not as written.
- `sf` takes from the successes, not from the sum. `cf` takes one from the successes, where it was a separate tally.
- A bonus is added to a success count or margin, where it used to be ignored.
- A lone `dc` is an error; write `1dc` or `flip`.
- `4dc` is a total. Write `4dcc1` for heads as a success count; the number is the same.
- There is one result, a total or a success count, instead of `sum`, `successes`, `failures` and `margin` side by side. Work the others out from the dice.
