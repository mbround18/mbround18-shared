# API contract: mbr-dice

```rust
DiceFormula::parse(&str) -> Result<DiceFormula>;   DiceFormula::source(&self) -> &str
resolve(&DiceFormula, &PlaceholderBindings, &mut impl Rng) -> Result<RollResolution>
breakdown(&str, &RollResolution, &PlaceholderBindings) -> Option<Breakdown>
rewrite_dice_terms(&str, impl FnMut(&TermView) -> Option<TermEdit>) -> Result<String>
replay(Recorded, Option<&str>, ReplayEdit, &mut impl Rng) -> Result<RollResolution>
lowest_die(&RollResolution, u32) -> Option<usize>
DieOutcome::counted(&self) -> &[i64]
MAX_FORMULA_LEN = 1_000; MAX_NESTING = 64; MAX_TOTAL_DICE = 1_000; MAX_ITERATIONS_PER_DIE = 100
```

`FormulaError` (alias `Error`) is `#[non_exhaustive]`. Names and signatures match
`thunderforge-dice`, so moving over is a change of dependency and imports.

Feature `wasm`: `validateFormula`, `roll`, `replayRoll`, `lowestDie`, as in ThunderForge's demo.
