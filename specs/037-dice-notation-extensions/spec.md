# Feature Specification: more dice notation for mbr-dice

**Feature Branch**: `037-dice-notation-extensions`

**Created**: 2026-12-22

**Status**: Implemented

**Input**: inbox proposal `2026-12-22-dice-notation-extensions`, kept in full as [research.md](research.md). The owner approved all seven additions on 2026-12-22, with the proposal's recommended answers. Not blocking.

## Context

Spec 036 covers what the two existing projects already roll. People arrive with formulas from other tools, and some common dice can't be written at all. This feature adds seven pieces of notation:

| Write | Also | Means |
|---|---|---|
| `d%` | | `d100` |
| `x` | `!` | Explode, as in 036 |
| `xp` | `!p` | Penetrating: explode, and each extra roll is worth 1 less |
| `xs` | `!!` | Compounding: explode, and count the die once, by its sum |
| `ds10` | | One more success for each match |
| `i1` | | Implode: on a match, roll once more and subtract it |
| `d{0,0,1,1,2,3}` | | A die with these faces |

Formulas are stored, so a spelling can't change its meaning later. Where a combination has no obvious meaning, it is an error for now: an error can be given a meaning later, but a meaning can't be taken back.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Paste a formula from another tool (Priority: P1)

A person types `d%` or `6d10!>=9`, as they would elsewhere, and it rolls.

**Why this priority**: these are the most common spellings the engine refuses today, and they need no new rules.

**Independent Test**: roll each spelling and its 036 equivalent with the same dice and compare.

**Acceptance Scenarios**:

1. **Given** `2d%`, **When** rolled, **Then** the result is that of `2d100` with the same dice.
2. **Given** `1d6!` and dice 6 then 3, **When** rolled, **Then** the total is 9.
3. **Given** `6d10!>=9cs>=8`, **When** rolled, **Then** the result is that of `6d10x>=9cs>=8` with the same dice.
4. **Given** `1d10!2=10` and dice that are always 10, **When** rolled, **Then** it explodes twice and totals 30.
5. **Given** `1d6!>4` and dice 4, **When** rolled, **Then** it does not explode, because `>` is strict.

---

### User Story 2 - Roll dice with their own faces (Priority: P1)

A person writes the faces of an unusual die instead of asking for it to be added to the engine.

**Why this priority**: one addition covers every numeric die that isn't 1 to N.

**Independent Test**: roll dice with listed faces and check the values, the modifiers and the odds.

**Acceptance Scenarios**:

1. **Given** `2d{0,0,1,1,2,3}` landing on the third and sixth faces, **When** rolled, **Then** the total is 4.
2. **Given** `d{-1,0,0,0,0,1}`, **When** rolled many times, **Then** 0 comes up about four times as often as 1.
3. **Given** `1d{1,2,5}x` and rolls 5 then 2, **When** rolled, **Then** the total is 7, because 5 is the highest face.
4. **Given** `d{}`, `d{1.5,2}` or `d{STAT,2}`, **When** parsed, **Then** it is an error with its position.

---

### User Story 3 - Explode in the other two ways (Priority: P2)

A person rolls penetrating or compounding dice.

**Acceptance Scenarios**:

1. **Given** `1d6xp` and dice 6, 6, 3, **When** rolled, **Then** the total is 6 + 5 + 2 = 13. The second 6 explodes again, because the face decides.
2. **Given** `1d6xpcs>=6` and dice 6, 6, 3, **When** rolled, **Then** there is 1 success, because the second 6 is worth 5.
3. **Given** `1d6xscs>=8` and dice 6 then 3, **When** rolled, **Then** there is 1 success, on the sum of 9. With `x` there would be none.
4. **Given** `1d6xscs>=3` and dice 6 then 3, **When** rolled, **Then** there is 1 success. With `x` there would be 2.
5. **Given** `1d6xscs` and dice 6 then 3, **When** rolled, **Then** there is 1 success, because 9 is at least the highest face.
6. **Given** `1d6xs` and dice 6 then 3, **When** rolled, **Then** the total is 9, the same as `1d6x`.

---

### User Story 4 - Score a double success (Priority: P2)

**Acceptance Scenarios**:

1. **Given** `3d10cs>=7ds10` and dice 10, 7, 2, **When** rolled, **Then** there are 3 successes.
2. **Given** `3d10cs>=7ds` and the same dice, **When** rolled, **Then** there are 3 successes, because a bare `ds` means the highest face.
3. **Given** `2d10cs>=7ds10cf=1` and dice 10, 1, **When** rolled, **Then** there is 1 success.
4. **Given** `1d10ds10` and a 10, **When** rolled, **Then** there is 1 success.

---

### User Story 5 - Implode (Priority: P2)

**Acceptance Scenarios**:

1. **Given** `1d10xoi1` and dice 1 then 7, **When** rolled, **Then** the total is -6.
2. **Given** `1d10xoi1` and dice 10 then 1, **When** rolled, **Then** the total is 11: the 1 is an added roll and doesn't implode.
3. **Given** `1d10i1` and dice 1 then 1, **When** rolled, **Then** the total is 0 and nothing more is rolled.
4. **Given** `1d10i` and dice 1 then 7, **When** rolled, **Then** the total is -6, because a bare `i` means the lowest face.
5. **Given** `3d10cs>=7i1`, **When** parsed, **Then** it is an error.

---

### User Story 6 - Explain, store and replay the new dice (Priority: P2)

**Acceptance Scenarios**:

1. **Given** a stored roll of each new kind, **When** replayed unchanged, **Then** nothing is drawn and the result is the same.
2. **Given** `1d10i1 + 5` with dice 1 and 7, **When** explained, **Then** the parts are -6 and 5, adding up to the total.
3. **Given** a stored roll of `d{0,0,1,1,2,3}` that holds a 4, **When** replayed, **Then** it is refused.
4. **Given** a roll stored by the 036 engine, **When** replayed, **Then** the result is the same as before.

### Edge Cases

- `xsf=1` still reads as `x` and `sf=1`, and `dsf=1` as `d` and `sf=1`, as in 036.
- `!!!`, `!!p`, `!o` and `! !` with a space are errors.
- `1d6!=6` explodes on a 6. It does not mean "not 6".
- A penetrating roll of 1 is worth 0.
- `1d{3}x` always explodes, so it is an error at the per-die limit, like `1d1x`.
- An imploding die can be worth less than nothing, and keep/drop ranks it by that value.
- If one roll matches both `x` and `i`, both happen.

## Requirements *(mandatory)*

### Functional Requirements

**Spellings**

- **FR-001**: `d%` MUST mean `d100`, with any count and any modifiers.
- **FR-002**: `!`, `!p` and `!!` MUST mean `x`, `xp` and `xs`, and take the same limits and conditions. They MUST be written without spaces inside them.
- **FR-003**: `>` MUST stay strict after every spelling.
- **FR-004**: No formula that is valid under 036 may change its result.

**Exploding**

- **FR-005**: `xp` MUST decide whether to go on by the natural face. Each added roll is worth its face less 1; the first roll is worth its face. The 1 does not build up along the chain.
- **FR-006**: `xs` MUST explode as `x` does. Counting MUST then test the die once, by its sum. A bare counting condition on such a die means the highest face or more.
- **FR-007**: `xp` and `xs` MUST accept a limit and a condition as `x` does (`xp2=6`, `xs>=5`). Repeating the same one means "either".
- **FR-008**: Combining `xp` or `xs` with each other, `x` or `xo` in one term MUST be an error. `x` with `xo` stays as in 036.

**Imploding**

- **FR-009**: `i` MUST test the die's first settled roll, after rerolls. On a match it rolls once and subtracts that roll. The subtracted roll never explodes, implodes or is rerolled. A bare `i` means the lowest face; repeating `i` means "either".
- **FR-010**: `i` with a modifier that counts roll by roll MUST be an error. It is allowed with `ms`, and with `xs`, which count by the sum.

**Counting**

- **FR-011**: `ds` MUST add one success for each match, whether or not `cs` also matches, and make the term a success count. A bare `ds` means the highest face, and repeating it means "either". `ds` with `ms`, or on a pool, MUST be an error.

**Faces**

- **FR-012**: `d{...}` MUST take one or more whole numbers, negative ones included, within the size limit for a die. A die lists at most 100 faces, because every die in a result carries its list. Each listed face is equally likely, so a repeated face is likelier. Expressions and placeholders among the faces MUST be an error.
- **FR-013**: Every modifier MUST work on such a die. Its highest and lowest faces are the largest and smallest listed.

**Order and limits**

- **FR-014**: The order MUST be: rerolls, explosions, implosion, the 1 off penetrating rolls, clamps on each roll, keep/drop, counting.
- **FR-015**: Every extra roll, imploding ones included, MUST count towards the limits on dice per roll and rolls per die. 036's safety rules (its FR-012 and FR-013) apply to all new notation.

**Reading and changing rolls**

- **FR-016**: A result MUST show each roll's natural face and say why it was made, so that penetrating and imploding rolls can be told from others.
- **FR-017**: Replay, explanation and rewriting MUST cover all the new notation, or decline when they can't be exact. Rewriting may print the letter spelling, and leaves listed faces as they are.
- **FR-018**: Rolls stored by the 036 engine MUST still load and replay to the same result.
- **FR-019**: The browser build MUST support the same notation, with new cases in the shared table.

**Documentation**

- **FR-020**: The guide MUST document each addition, the new order and the errors. It MUST say that `>` is strict where some tools read it as "or more", and that an exploded die is kept or dropped whole. Its new example formulas MUST be tested, and MUST NOT name particular games.

### Key Entities

- **Die sides**: a number, Fate, coin or, now, a list of faces.
- **Reason for an extra roll**: reroll or explosion and, now, penetrating explosion or implosion.

## Success Criteria *(mandatory)*

- **SC-001**: Every acceptance scenario above passes.
- **SC-002**: The 036 tests and shared case table pass with no expectation changed.
- **SC-003**: At least 10,000 generated formulas that include the new notation run with no crash, each giving a result within the published limits or an error.
- **SC-004**: Every new kind of roll gives identical results natively and in the browser, and replays to the same result.
- **SC-005**: Over 60,000 rolls of a die with six listed faces, each face comes up within 5% of its expected share.

## Out of scope

Matching sets, labels, keeping the middle dice, counting across a pool, symbol dice, and shortcuts for one game. [research.md](research.md) has the reasons.

## Assumptions

- 036 has not been released, so its result types can still change. Releasing both together avoids a breaking change for the projects that adopt it.
- Rolls stored with the new notation need not load in versions without it.
- Three rules here go beyond the proposal: a bare count on a compounding die means "or more" (FR-006), explosion kinds don't mix (FR-008), and imploding dice can't be counted roll by roll (FR-010).
