# Feature Specification: placeholders in modifiers, and labels, for mbr-dice

**Feature Branch**: `038-dice-placeholders-labels`

**Created**: 2026-12-22

**Status**: Implemented

**Input**: "Placeholders in modifiers" and "labels", the two additions recommended after specs 036 and 037. The owner approved both on 2026-12-22, to be built before the first release of `mbr-dice`.

## Context

A formula can take a pool size or a bonus from a character sheet, but the numbers in its modifiers are fixed. Any game whose target number changes has to build the formula as text for each roll. And a result can't say which dice were which kind of damage, so a caller has to guess or roll them apart.

| Write | Means |
|---|---|
| `(POOL)d10cs>=(TARGET)`, `4d6kh(KEEP)`, `1d20ms(DC + 2)` | A modifier's number worked out from the bindings |
| `2d6[fire] + 1d8[cold] + STR[slashing]` | Parts with a label, carried into the result and its explanation |

As in 037, a combination with no obvious meaning is an error for now.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Take a modifier's number from the bindings (Priority: P1)

A person saves one formula, and each roll supplies the current target number.

**Why this priority**: it is the biggest gap. Without it, callers build formulas from strings.

**Independent Test**: roll each formula with a binding, and the same formula with the number written in, on the same dice; compare.

**Acceptance Scenarios**:

1. **Given** `(POOL)d10cs>=(TARGET)`, POOL 3, TARGET 7 and dice 7, 6, 10, **When** rolled, **Then** there are 2 successes.
2. **Given** `4d6kh(KEEP)`, KEEP 3 and dice 1, 4, 5, 6, **When** rolled, **Then** the total is 15.
3. **Given** `1d20ms(DC + 2)`, DC 10 and a 15, **When** rolled, **Then** the margin is 3.
4. **Given** `1d6x(TIMES)=(FACE)`, TIMES 1, FACE 6 and dice 6, 6, **When** rolled, **Then** it explodes once and totals 12.
5. **Given** `{1d6, 1d8, 1d10}kh(KEEP)`, KEEP 2 and dice 3, 5, 9, **When** rolled, **Then** the total is 14.
6. **Given** `4d6kh(KEEP)` with no value for KEEP, **When** rolled, **Then** it is an error that names KEEP.
7. **Given** `4d6kh(1d4)`, **When** parsed, **Then** it is an error.

---

### User Story 2 - Label the parts of a roll (Priority: P1)

A person labels each part with its kind of damage, and the caller applies resistances from the result.

**Why this priority**: the label belongs in the stored result, which is cheaper to change before a release than after.

**Independent Test**: roll a labelled formula and check that each die and each part of the explanation has its label, and that the total is that of the formula without labels.

**Acceptance Scenarios**:

1. **Given** `2d6[fire] + 1d8[cold]`, **When** rolled, **Then** the first two dice are labelled `fire`, the third `cold`, and the total is that of `2d6 + 1d8` with the same dice.
2. **Given** `2d6[fire] + STR[slashing] + 1`, **When** explained, **Then** the parts are two labelled `fire`, one `slashing`, and one without a label.
3. **Given** `2d20kh1[to hit]`, **When** rolled, **Then** both dice have the label, the dropped one included.
4. **Given** `{2d8[fire], 3d6[cold]}kh1`, **When** rolled, **Then** every die has the label of its item.
5. **Given** `2d6[]`, `2d6[fire`, `2d6[a][b]`, `2d6[fire]kh1` or `(2d6 + 1)[fire]`, **When** parsed, **Then** it is an error with its position.

---

### User Story 3 - Store, replay and rewrite them (Priority: P2)

**Acceptance Scenarios**:

1. **Given** a stored roll using either addition, **When** replayed with its bindings, **Then** nothing is drawn and the result is the same.
2. **Given** the same stored roll and a higher TARGET, **When** replayed, **Then** the dice stay and the successes are counted again.
3. **Given** a stored roll and a reshaped formula with other labels, **When** replayed, **Then** the dice have the new labels.
4. **Given** `1d20ms(DC)[to hit]`, **When** a die is added and the highest kept, **Then** the formula is `2d20kh1ms(DC)[to hit]`.
5. **Given** a roll stored before this feature, **When** loaded and replayed, **Then** the result is the same as before.

### Edge Cases

- A value that isn't whole is rounded to the nearest whole number, as a dice count and size are. `floor( )` and `ceil( )` round it the other ways.
- A negative number to keep or drop, or a negative limit on explosions, is an error. A negative target is not.
- `x(N)` means "on N", as `x6` does. `x(N)=6` means "at most N times, on a 6".
- `kh(9)` on four dice keeps all four, as `kh9` does.
- `(2[a])d6[b]` rolls two dice labelled `b`. The label on the count is accepted and has no effect.
- Labels may hold any language, digits and punctuation.

## Requirements *(mandatory)*

### Functional Requirements

**Numbers in modifiers**

- **FR-001**: Every modifier that takes a number, on dice and on pools, MUST also take an expression in parentheses: numbers, placeholders, arithmetic and the rounding functions. This includes the number in a condition and the limit on explosions.
- **FR-002**: Dice and pools inside a modifier's parentheses MUST be an error when the formula is parsed. So MUST a placeholder without parentheses.
- **FR-003**: The value MUST be worked out once per term, before any of its dice are rolled, and rounded as a dice count is. A value outside the range allowed for a written number MUST be an error.
- **FR-004**: A placeholder without a value MUST be an error that names it, even when the term rolls no dice.
- **FR-005**: The faces of `d{...}` and the called face of a coin (`dcc1`) stay fixed numbers.
- **FR-005a**: Inside a modifier's parentheses a placeholder's name MAY begin with `d`, since nothing there is dice. Elsewhere such a word is still dice, so it can't be a name.
- **FR-005b**: `flip`, in any case, MUST mean `1dc`. `dc` without a count MUST be an error that suggests both (owner's decision, 2026-12-22). `dcc1` without a count still works.

**Labels**

- **FR-006**: A dice term, a number or a placeholder MAY be followed by one label in square brackets. On a dice term it comes after the modifiers. A label anywhere else MUST be an error.
- **FR-007**: A label MUST be 1 to 64 bytes once spaces around it are removed, and MUST NOT hold square brackets or control characters. Every die in a result carries its label, so its length needs a limit.
- **FR-008**: A label MUST NOT change any draw, value or kind of result.
- **FR-009**: Each die in a result MUST hold its term's label, dropped dice included. Each part of an explained sum MUST hold its label.
- **FR-010**: Results without labels MUST be stored exactly as before.

**Everything else**

- **FR-011**: No formula that is valid under 037 may change its result, except a `dc` without a count and a placeholder named `flip` (FR-005b).
- **FR-012**: Replay MUST take labels and modifier values from the formula and bindings it is given, not from the stored dice.
- **FR-013**: Explanation and rewriting MUST cover both additions. An edit MUST be able to see a term's label.
- **FR-014**: The browser build MUST support both, with new cases in the shared table.
- **FR-015**: The guide MUST document both, their errors, and that a label is text someone typed, to be escaped like any other when shown.

### Key Entities

- **Die outcome**: now with an optional label.
- **Part of an explained sum**: now with an optional label.

## Success Criteria *(mandatory)*

- **SC-001**: Every acceptance scenario above passes.
- **SC-002**: The tests and shared cases of 036 and 037 pass with no expectation changed.
- **SC-003**: At least 10,000 generated formulas that use the additions are rolled with no crash, each giving a result within the published limits or an error.
- **SC-004**: For each of those that rolls, writing the numbers in and removing the labels gives the same dice and result.
- **SC-005**: Both additions give identical results natively and in the browser.

## Out of scope

Labels on groups and pools, totals per label, placeholders among listed faces, and dice inside a modifier. The first two can be worked out from the labelled parts.

## Assumptions

- `mbr-dice` has not been released, so its result types can still gain fields. 036, 037 and 038 should ship in one release.
- Three rules go beyond what was proposed: arithmetic is allowed in a modifier's parentheses, its value is rounded, and labels are at most 64 bytes.
