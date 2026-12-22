# Implementation Plan: mbr-dice, shared dice notation

**Branch**: `036-dice-notation` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

## Summary

A new crate, `mbr-dice`, ported from `thunderforge-dice` at `709eac75` with its module layout:
`parser` → `ast` → `eval`, with `breakdown`, `rewrite` and `replay` over them and an optional
`wasm` façade. Changes are in how a die's value is made up (`DieOutcome::counted`), the draw
(`draw.rs`), the modifier reader (`keywords.rs`) and the limits.

## Technical Context

**Language**: Rust 2024, workspace toolchain.

**Dependencies**: `serde`, `rand_core` 0.10, `thiserror`. Feature `wasm` adds `wasm-bindgen` and
`serde_json`. Dev: `rand_chacha`, `serde_json`, `wasm-bindgen-test`. All already in the workspace.

**Storage**: none. **Target**: native and `wasm32-unknown-unknown`. **Type**: library crate.

**Constraints**: a formula at every limit must evaluate on a 2 MiB stack in a debug build.

## Constitution Check

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | PASS | Pure logic with no vendor or transport. The one outside input, randomness, is the `rand_core::Rng` trait. |
| I. In-memory adapter | PASS | Any seeded `Rng` serves; the guide shows one. |
| II. One line, one file | PASS | The README and `lib.rs` example is a doctest; `llms.md`; `docs/guides/dice.md`; CHANGELOG. |
| III. Strict Rust | PASS | No unsafe, `thiserror`, `#[non_exhaustive]` error, `default = []`, workspace lints. |
| IV. Deterministic tests | PASS | Scripted or seeded draws only. Property tests use `rand_chacha` with fixed seeds (R7). |
| V. Observability | N/A | A pure function with no I/O. The caller's span covers it. |

## Project Structure

```text
crates/mbr-dice/
├── src/{lib,ast,error,keywords,parser,draw,eval,breakdown,rewrite,replay,wasm}.rs
├── src/*_tests.rs          # ported unit tests
├── fixtures/rolls.json     # shared by the native and wasm runs
└── tests/{notation,hostile,stored,fixtures,wasm}.rs
docs/guides/dice.md
```

## Complexity Tracking

| Addition | Why | Simpler option rejected |
|---|---|---|
| A new crate | Two projects need it, and no existing crate is about dice or formulas | Leaving two engines that disagree |
