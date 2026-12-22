# mbr-dice

Tabletop dice notation: parse a formula such as `4d6kh3 + STAT`, roll it with your own randomness, and explain, reshape or replay the result. Pure, and builds for wasm32.

```rust
use mbr_dice::{DiceFormula, PlaceholderBindings, resolve};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

# fn main() -> mbr_dice::Result<()> {
let formula = DiceFormula::parse("2d20kh1 + 5")?;
let mut rng = ChaCha20Rng::seed_from_u64(7); // seed from the operating system for real rolls
let roll = resolve(&formula, &PlaceholderBindings::new(), &mut rng)?;
println!("{:?} from {:?}", roll.kind, roll.dice);
# Ok(())
# }
```

See [`llms.md`](llms.md) and [`docs/guides/dice.md`](../../docs/guides/dice.md).
