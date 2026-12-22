# Proposal: more dice notation for mbr-dice

Follows spec 036. The owner approved the whole first batch and the recommended rules on 2026-12-22; [spec.md](spec.md) is what will be built, and it wins where the two differ. This is the proposal as approved.

## Problem

036 covers what ThunderForge and bubbles already roll. A survey of other tools shows shapes neither can write today, and spellings people will bring with them from elsewhere.

## Already covered by 036

- Exploding dice (`x`, `x>=9`, `x2=6`, `xo`), and the better of two exploding dice (`{1d8x, 1d6x}kh1`).
- Fate dice (`4dF + SKILL`). Rerolling one or all of them is `replay`, or a new roll.
- Success pools with rerolled 10s, 9s or 8s, and ones that cancel.
- Best two of a mixed pool (`{1d6, 1d8, 1d10}kh2`). The dropped dice and their sizes are in the result, so an effect die can be picked from them.
- Two-digit rolls (`1d6 * 10 + 1d6`), clamps, coins.

## Recommended: first batch

| Add | Meaning | Why |
|---|---|---|
| `d%` | `d100` | Every tool surveyed that documents dice types has it |
| `!`, `!>=5` | Another spelling of `x` | The usual spelling outside Foundry |
| `xp`, `!p` | Penetrating: explode, each extra roll less 1. The face, before the 1 comes off, decides whether it goes on | rpg-dice-roller, Roll20; HackMaster |
| `xs`, `!!` | Compounding: explode, then count the die's sum once instead of each roll | rpg-dice-roller, Roll20. Totals and keep/drop already treat a chain as one die, so only counting changes |
| `ds10` | A match scores one more success | Exalted's double tens. `cs>=7cs10` can't say it: it means "either" |
| `i1` | Implode: on a match, roll once more and take it off | Dice Maiden; Cyberpunk RED checks are `1d10xoi1` |
| `d{0,0,1,1,2,3}` | A die with these faces, whole numbers | AnyDice. Covers odd dice of every kind, and the Fate variant with four blanks: `d{-1,0,0,0,0,1}` |

## Later, when a project needs it

- **Matching sets** (One-Roll Engine width and height; Roll20 `mt`). The result is a list of sets, so it needs a new result kind, or a helper that groups the dice of a finished roll. I'd start with the helper.
- **Labels**, `2d6[fire] + 1d8[cold]`, carried into the breakdown.
- **Keep the middle**, `3d20km1`. AnyDice, Dice Maiden.
- **Counting in pools**, `{2d6, 1d8}cs>=5`. `2d6cs>=5 + 1d8cs>=5` works if the test is per die.

## Not recommended

- **Symbol dice** (Genesys, Star Wars). Their results are several cancelling tallies, not a number. A caller can roll the dice and look each face up in its own table.
- **Game shortcuts** such as `4cod` or `sr6`. They are rules of one game and belong to that project; Dice Maiden has dozens and its two versions disagree about some of them.
- **Sorting, unique, repeats** (`6x4d6kh3`). Display, or a loop in the caller.
- **Dice that change size as they explode.** Only one small tool has them.

## Rules to settle

1. **`!>4`.** Roll20 reads it as 4 or more; ours, Foundry and Sophie's Dice read `>` as strictly more. Recommended: stay strict everywhere, and say so in the guide.
2. **Exploded dice and keep.** rpg-dice-roller treats every extra roll as its own die, so `4d6!kh3` can keep part of a chain. 036 keeps or drops the whole chain. Recommended: leave it, and note it in the guide beside `!`.
3. **`!!` means compounding** here, as in Roll20, though not in Sophie's Dice.

## Cost

`ChainStep` and `DieSides` get new variants, so code that matches on them needs new arms, and rolls stored with them won't load in older versions. Replay, `breakdown`, the rewriter and the wasm fixtures each need the new modifiers.

## Acceptance

- Every row in the first batch parses, rolls, prints, replays and explains itself, or declines to explain.
- Penetrating, imploding and compounding dice have scripted tests for a two-roll chain and for counting.
- No formula valid under 036 changes meaning.

## Sources

- Foundry: <https://foundryvtt.com/article/dice-modifiers/>, <https://foundryvtt.com/article/dice-advanced/>
- rpg-dice-roller: <https://dice-roller.github.io/documentation/guide/notation/modifiers.html>
- Roll20: <https://help.roll20.net/hc/articles/360037773133>. The page refuses automated reading, so its rules here come from search extracts; check them by hand.
- AnyDice: <https://anydice.com/docs/>
- Dice Maiden: <https://github.com/Humblemonk/dicemaiden-rs/blob/main/roll_syntax.md>
- Sophie's Dice: <https://sophiehoulden.com/dice/documentation/notation.html>
- avrae/d20: <https://github.com/avrae/d20>
- General terms: <https://en.wikipedia.org/wiki/Dice_notation>, <https://en.wikipedia.org/wiki/One-Roll_Engine>, <https://en.wikipedia.org/wiki/Cortex_Prime>
- Genesys symbols and HackMaster's own text could not be read; those lines are from general knowledge.
