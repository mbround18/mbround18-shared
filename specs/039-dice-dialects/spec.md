# Feature Specification: a ThunderForge dialect and adjustable limits for mbr-dice

**Feature Branch**: `039-dice-dialects`

**Created**: 2026-12-22

**Status**: Implemented

**Input**: ThunderForge asked `mbr-dice` to read the formulas and rolls it has already stored, so that it can replace its own `thunderforge-dice` crate without rewriting its users' data. The owner approved it on 2026-12-22, with `mbr-dice`'s newer notation allowed in the dialect.

## Context

ThunderForge's worlds hold formulas in items, abilities, sheets and macros, and records of past rolls. They were written for `thunderforge-dice` at commit `4cfbf6f0`. Most mean the same in `mbr-dice`, but a few read differently without any error, which is worse than being refused:

| Formula | In `thunderforge-dice` | In `mbr-dice` |
|---|---|---|
| `6d6xcs>=5` | Tests each die's sum once | Tests every roll |
| `4d6xmin3` | Raises the die's sum | Raises each roll |
| `4d6kh3kl2` | Each acts on all four dice | The second acts on the three left |
| `6d6r1r2` | Rerolls 1s only | Rerolls 1s and 2s |
| `6d6cs>=4ms2` | Ignores the `cs` | An error |
| `6d6xod` | `x`, then `od` | `xo`, then `d` |
| `1d20 + DC` | Adds a coin | An error |

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Roll a stored formula as before (Priority: P1)

A ThunderForge world is opened after the switch, and every formula in it rolls as it did.

**Why this priority**: without it, ThunderForge has to rewrite its users' formulas, or change what they mean.

**Independent Test**: roll a list of formulas with the same seeds in the dialect, and compare with rolls recorded from `thunderforge-dice` at `4cfbf6f0`.

**Acceptance Scenarios**:

1. **Given** the formulas in ThunderForge's packs and specs, and the edge cases above, **When** rolled in the dialect with the recorded seeds, **Then** the totals, successes, and each die's rolls, value and kept state are the same.
2. **Given** `1d6xyz`, `6d6ro<3` or `4d6kh1.5`, **When** parsed in the dialect, **Then** it is an error, as it was.
3. **Given** `6d6xcs>=(TARGET)[to hit]`, **When** rolled in the dialect, **Then** the newer notation works and the dialect's meaning of `x` with `cs` holds.
4. **Given** any formula, **When** parsed without naming a dialect, **Then** nothing has changed.

---

### User Story 2 - Keep a caller's own limits (Priority: P1)

ThunderForge refuses dice of more than 10,000 sides and formulas more than 32 levels deep. It keeps doing so.

**Why this priority**: the limits protect a server from its users' text. Losing one is a regression.

**Independent Test**: with ThunderForge's limits, try a formula at each limit and one past it.

**Acceptance Scenarios**:

1. **Given** ThunderForge's limits, **When** a formula has 1,001 characters or is 33 levels deep, **Then** it is an error, and one of 1,000 characters or 32 levels is not.
2. **Given** the same limits, **When** `1d10001` or `4294967297d6` is rolled, **Then** it is an error, never a smaller roll.
3. **Given** a stack of 512 KiB, **When** 1,000 characters of nested text are parsed, **Then** it is an error and not a crash.

---

### User Story 3 - Read stored rolls (Priority: P1)

**Acceptance Scenarios**:

1. **Given** a roll stored by ThunderForge, **When** loaded and stored again, **Then** the JSON is the same. One from before it recorded why a die was rolled again gains an empty `steps`.
2. **Given** a die that exploded, rerolled, penetrated or imploded, **When** asked for its natural value, **Then** the answer is what it was worth before `min` or `max`.
3. **Given** a stored roll and its formula, **When** replayed, reshaped or explained in the dialect, **Then** the dialect's meaning is used.

### Edge Cases

- In the dialect `flip` is a coin, not a placeholder, as it is everywhere since 038. This is the one formula whose meaning changes on purpose.
- A modifier's number over 4,294,967,295 is an error here. `thunderforge-dice` read it.
- A limit above the crate's own has no effect. Limits can only be made stricter.

## Requirements *(mandatory)*

### Functional Requirements

**The dialect**

- **FR-001**: A caller MUST be able to choose a dialect when parsing. The default is `mbr-dice`'s own, unchanged.
- **FR-002**: In the ThunderForge dialect, every formula that `thunderforge-dice` at `4cfbf6f0` accepts MUST give the same result for the same draws, except as listed under Edge Cases.
- **FR-003**: In the dialect, counting MUST test each die's whole value once, and `min` and `max` MUST clamp that value after keep and drop have ranked the dice.
- **FR-004**: In the dialect, a bare `cs`, `cf` or `sf` MUST mean "equal to the highest face", exploding or not. After `xs`, which is newer, it keeps the meaning it has in 037.
- **FR-005**: In the dialect, each keep and drop MUST act on all of the dice, and a die stays only if every one of them leaves it.
- **FR-006**: In the dialect, when a modifier other than keep, drop, `min` and `max` is repeated, the first MUST count. `ms` MUST hide every other count, and otherwise `eo`, then `od`.
- **FR-007**: In the dialect, a fraction in a condition, `min`, `max` or `ms` MUST be cut to a whole number, and in a keep or drop it MUST be an error.
- **FR-008**: In the dialect, a pool MUST ignore the older modifiers other than keep and drop. Newer ones are an error, as they are in a pool today.
- **FR-009**: In the dialect, `dc` without a count MUST be one coin, and a run of letters MUST be split into the older modifiers when it can be.
- **FR-010**: Notation from 036, 037 and 038 that `thunderforge-dice` refused MUST work in the dialect (owner's decision, 2026-12-22). Text that neither understands MUST be an error.

**Limits**

- **FR-011**: A caller MUST be able to lower the limits on length, depth, sides, dice per roll and extra rolls per die. Going over one MUST be an error, never a smaller roll.
- **FR-012**: The depth limit MUST count operators in a chain as well as nesting, as ThunderForge's does.
- **FR-013**: ThunderForge's dialect and limits MUST be available together as one ready-made choice.

**Everything else**

- **FR-014**: Replaying, explaining and rewriting MUST accept the same choice, and use it for every formula they read.
- **FR-015**: A die MUST offer its natural value. A die stored without the reasons for its rolls is worth its last one.
- **FR-016**: The browser build MUST offer the dialect to a page, without changing what existing calls do.
- **FR-017**: The guide MUST document the dialect, the limits and the natural value.

## Success Criteria *(mandatory)*

- **SC-001**: Every acceptance scenario above passes.
- **SC-002**: The tests and shared cases of 036, 037 and 038 pass with no expectation changed.
- **SC-003**: At least 200 formulas, including pairs of every older modifier, match rolls recorded from `thunderforge-dice`.
- **SC-004**: The dialect gives identical results natively and in the browser.

## Out of scope

Rewriting a dialect formula into `mbr-dice`'s own notation. Some have no equivalent, such as `4d6xmin3`, and reading them as they are removes the need.

## Assumptions

- The recorded rolls are kept as test data. `mbr-dice` doesn't depend on `thunderforge-dice`. The owner holds the rights to both.
- `mbr-dice` 0.6.0 has one known user, so a Rust signature in the browser module may gain a parameter. Calls from JavaScript keep working.
