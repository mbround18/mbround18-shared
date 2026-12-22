# Feature Specification: mbr-dice, shared dice notation

**Feature Branch**: `036-dice-notation`

**Created**: 2026-12-22

**Status**: Implemented

**Input**: inbox proposal `2026-12-22-dice-notation`, adopted by the owner on 2026-12-22 with its recommended answers. The owner holds the rights to both sources and approved relicensing their dice code from ThunderForgeVTT (AGPL-3.0) and bubbles-game-system (no licence file) to this repository's Apache-2.0. Not blocking.

## Context

ThunderForgeVTT and bubbles-game-system each wrote a dice-notation engine. They cover the same ground and answer differently for the same formula: an exploding d6 that rolls 6 then 3 is worth 3 in one and 9 in the other. A third project would write a third.

This feature is one engine that both can use. It starts from ThunderForge's, which has the wider grammar, fixes the defects found in it, and adds the notation only bubbles has.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Roll a formula and see every die (Priority: P1)

A developer passes a formula such as `4d6kh3 + STAT`, the values of its placeholders and a source of randomness. They get the total, or the number of successes, and every die with its whole chain of rolls.

**Why this priority**: this is the engine; everything else reads its result.

**Independent Test**: resolve formulas with scripted dice and compare the result.

**Acceptance Scenarios**:

1. **Given** `1d6x` and dice 6 then 3, **When** it is rolled, **Then** the total is 9 and the die lists both rolls and that the second was an explosion.
2. **Given** `2d6min3kl1` and dice 1 and 2, **When** it is rolled, **Then** both dice are worth 3 and one of them is kept.
3. **Given** `1d6x6cs>=3` and dice 6 then 3, **When** it is rolled, **Then** there are 2 successes, because each added roll is counted.
4. **Given** `1d20 + STAT` with no value for `STAT`, **When** it is rolled, **Then** it is an error that names `STAT`.

---

### User Story 2 - Accept formulas from strangers (Priority: P1)

A service lets its users type formulas. No formula can crash the service, hang it, or be quietly read as something else.

**Why this priority**: deep nesting overflows the stack today, which ends the whole process.

**Independent Test**: feed generated and hostile formulas and check that each gives a result or an error.

**Acceptance Scenarios**:

1. **Given** 200,000 nested parentheses and a 2 MiB stack, **When** parsed, **Then** it is an error.
2. **Given** `4294967297d6` or `1d4294967296`, **When** rolled, **Then** it is an error, not one die or a zero-sided die.
3. **Given** `1d6x>=1`, **When** rolled, **Then** it is an error once the per-die limit is reached.
4. **Given** `1d6kh1.5` or `{1d6, 1d8}cs>=3`, **When** parsed, **Then** it is an error rather than an ignored part.

---

### User Story 3 - Write either project's notation (Priority: P2)

A person writes the shorthand they know from either project: `4d6k3`, `4d6d1`, `6d10x5=10`, `3dcc1`, `3d6even`, `5d10cs>=6df=1`, `1d6xcs>=3`.

**Independent Test**: a table of formulas with scripted dice and expected results.

**Acceptance Scenarios**:

1. **Given** `4d6d1`, **When** rolled, **Then** the lowest die is dropped.
2. **Given** `1d10x2=10` and dice that are always 10, **When** rolled, **Then** it explodes twice and totals 30.
3. **Given** `3dcc0` and one tails, **When** rolled, **Then** there is 1 success.
4. **Given** `1d6xcs>=3`, **When** parsed, **Then** it reads as an explosion and a success count.

---

### User Story 4 - Explain, reshape and replay a roll (Priority: P2)

A developer shows a roll as arithmetic, adds advantage to a formula without editing text, or rolls one die of a stored roll again while the rest stay as they fell.

**Acceptance Scenarios**:

1. **Given** `1d6x + 2` with dice 6 and 3, **When** explained, **Then** the parts are 9 and 2, adding up to the total.
2. **Given** a stored roll, **When** replayed unchanged, **Then** nothing is drawn and the result is the same.
3. **Given** a stored roll written before chains recorded their steps, **When** read, **Then** it loads, and its extra rolls count as rerolls.

---

### User Story 5 - The same dice in a browser (Priority: P3)

A page without a server rolls with the same rules. The same formula, placeholder values and seed give the same result in the browser and on the server.

**Acceptance Scenarios**:

1. **Given** the shared case table, **When** run natively and in WebAssembly, **Then** every result is identical.

### Edge Cases

- `0d6` is 0 with no dice.
- Dropping or keeping more dice than there are drops or keeps them all.
- Several keep/drop modifiers each act on the dice still in play: `4d6kh3kl1` is the lowest of the best three.
- A source of randomness that is stuck on one value cannot hang a roll.
- A placeholder bound to infinity or "not a number" is an error.
- A stored roll holding a face its die doesn't have is refused by replay.

## Requirements *(mandatory)*

### Functional Requirements

**Rolling**

- **FR-001**: The engine MUST take its randomness from the caller and never create its own.
- **FR-002**: A result MUST hold every die rolled, dropped ones included, each with its full chain and the reason for each extra roll.
- **FR-003**: An explosion MUST add to the die. A reroll MUST replace the roll before it.
- **FR-004**: Modifiers MUST apply in a fixed order, however they are written: rerolls, explosions, clamps, keep/drop, counting.
- **FR-005**: A clamp MUST act on each roll that counts. Keep/drop MUST rank a die by the sum of its rolls that count, after clamping. Counting MUST test each roll that counts, so an exploded die can score more than once.
- **FR-006**: `cf` MUST subtract from the successes, and `df` MUST mean the same.
- **FR-007**: Every face of a die MUST be equally likely: a draw that would favour some faces is redrawn, a bounded number of times.

**Notation**

- **FR-008**: The grammar MUST cover arithmetic, parentheses, `floor`/`ceil`/`round`/`abs`, placeholders, numeric, Fate and coin dice, dice counts and sizes that are themselves formulas, and pools.
- **FR-009**: It MUST accept `k`, `d`, `df`, `even`, `odd`, a limited explosion (`x5=10`) and a called coin face (`dcc0`, `dcc1`).
- **FR-010**: Modifiers MUST be readable when written together (`xcs`, `r1xkh1`). A run of letters that isn't made only of modifiers MUST be an error.
- **FR-011**: Nothing written may be ignored. Repeating a condition modifier means "either". A pool modifier other than keep/drop, a fractional modifier number and a second `ms`, or `ms` with other counting, MUST be errors.

**Safety**

- **FR-012**: Formula length, nesting, dice per roll and extra rolls per die MUST have published limits, and going over one MUST be an error.
- **FR-013**: No formula, bindings or stored roll may cause a panic, a hang or a wrapped number.

**Reading and changing rolls**

- **FR-014**: The engine MUST explain a sum of dice and constants part by part, and a success count die by die, and MUST decline when it can't do so exactly.
- **FR-015**: It MUST rewrite the dice of a formula and print it so that it reads back as the same formula.
- **FR-016**: It MUST replay a stored roll, with an optional reshaped formula or one die rolled again. Replay applies the current rules.
- **FR-017**: Rolls stored by ThunderForge MUST still load, including those without steps.
- **FR-018**: A browser build MUST offer validate, roll, replay and lowest die under the names ThunderForge's demo uses.

**Sharing**

- **FR-019**: Comments, tests and docs MUST NOT refer to particular games or to a consumer's specs.
- **FR-020**: A guide MUST document the grammar, the order of modifiers and the limits, and list what changes for each project.

### Changed from ThunderForge

Ported tests keep their expectations except where a rule above changed them:

| Ported test | Was | Now | Rule |
|---|---|---|---|
| `explode_chain_on_max_face` | `1d6x` with 6, 6, 2 is 2 | 14 | FR-003 |
| `genie_manifestation_roll_composes_keep_explode_and_success_count` | exploded die is 3; 1 success | 9; 2 successes | FR-003, FR-005 |

Four tests were also renamed to neutral names, with the same assertions (FR-019). Behaviour that no ported test covered but that also changes: clamps before keep/drop; several keep/drops acting on what is left; `cs`, `cf`, `eo` and `od` combining instead of one hiding the others; and the new errors in FR-011 and FR-012.

### Key Entities

- **Formula**: text that has been checked; the only thing that can be rolled.
- **Resolution**: the formula, its dice, and a total or a success count.
- **Die outcome**: sides, chain of rolls, reason for each extra roll, kept or dropped, final value.

## Success Criteria *(mandatory)*

- **SC-001**: Every ported test passes, apart from the two expectations listed above.
- **SC-002**: At least 10,000 generated formulas run with no panic, each giving a result within the published limits or an error.
- **SC-003**: The shared case table gives identical results natively and in WebAssembly.
- **SC-004**: Every formula in the round-trip corpus prints and reads back as the same formula.
- **SC-005**: A project can roll its first formula from the README example in under 15 lines.

## Assumptions

- What a result means (hits, criticals, advantage), storing rolls, animation, and HTTP or GraphQL types stay in each project.
- Counting each added roll follows bubbles and common dice-pool rules. The proposal left it open.
- Moving either project over is a separate decision. ThunderForge is fixing its own copy meanwhile.
