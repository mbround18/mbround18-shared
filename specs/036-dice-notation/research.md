# Research: mbr-dice

**R1. What a die is worth.** The rolls that count are the last reroll and every explosion after it.
`DieOutcome::counted()` returns that slice of `rolls`, derived from `steps`. Clamps act on each,
`final_value` is their sum, and counting tests each. *Alternative*: count the sum once. Rejected:
`x=10cs=10` would score a rolled 10 as nothing once it had exploded.

**R2. Records without steps.** If `steps` doesn't have one entry per extra roll, every extra roll is
a reroll, so only the last counts. That is what those records meant when they were stored.

**R3. Limits.** Text is capped at 1,000 bytes and nesting at 64. Nesting alone isn't enough, since
`1+1+1…` builds a tree as deep as it is long. The byte cap bounds that, and a test evaluates,
prints and drops the longest chain on a 2 MiB stack.

**R4. Numbers.** Modifier numbers must be whole and at most `u32::MAX`. With at most 1,000 dice no
sum can then overflow `i64`. Counts and sizes are range-checked before conversion.

**R5. Reading joined modifiers.** The tokenizer still reads a run of letters as one word. The word is
split into the fewest known keywords, preferring longer first ones on a tie (`xodd` is `x odd`,
`xod` is `xo d`). A word that can't be fully split is an error. A space always separates.

**R6. Uniform faces.** Reject draws above the largest multiple of `sides`, then take the remainder.
Small draws map to faces as before, so scripted tests still hold. After 64 rejections in a row (under
one in 2^64 for real randomness) the draw is used as it is, so a stuck generator can't hang a roll.

**R7. Property tests.** `proptest` isn't in the workspace. A seeded `rand_chacha` generator building
formulas from grammar fragments gives the same coverage and a fixed run, with no new dependency.

**R8. Called coin faces.** `dcc0` is read as `dc` with `cs=0`, so nothing else needs to know about it.

**R9. Printing.** The rewriter parses its own output before returning it, so an edit that goes over
a limit is an error rather than a formula nobody can read.
