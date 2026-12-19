# Implementation Plan: video scenes, looping clips and picture-first composition

**Branch**: `024-video-scene` | **Date**: 2026-12-19 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/024-video-scene/spec.md`

## Summary

Move the glue from the 2026-12-19 tavern run into `mbr-videogen`, in two layers:

1. **The port** (no new dependency). `VideoRequest` gains `with_duration` and `with_loop`. A `ClipPlan` in the core turns a request into "make at least N frames, keep M after a K-frame cross-fade", and a pure `crossfade_loop` blends the frames. `mem` and `local` honour both, and `testkit` checks them. `GeneratedClip::duration()` reports the length. `LocalVideoGeneratorBuilder::long_clips()` allows 265 frames at 768 × 512.
2. **`compose`, an opt-in feature.** `Scene` is a builder over the `mbr_imagegen::ImageGenerator` and `VideoGenerator` ports. It makes candidate first frames at the clip's shape, chooses one, animates it with the motion description, reports progress and returns everything used. It depends on `mbr-imagegen`'s core only, not its `local` feature.

## Technical Context

**Language/Version**: Rust 1.100.1 (edition 2024), MSRV 1.99.1

**Primary Dependencies**:
- No new crates.
- `compose` adds the existing optional `mbr-imagegen` dependency without features. That needs the manifest change in R6.

**Storage**: N/A

**Testing**:
- `cargo test` with `mem,testkit,local,compose` on the CPU.
- Scenes are tested with `mbr_imagegen::MemGenerator`, `MemVideoGenerator`, and recording fakes inside the tests.
- One `#[ignore]` GPU test reproduces the tavern loop (`make test-gpu`).

**Target Platform**: Linux, plus whatever the consumer's adapters target. The scene code is platform-neutral.

**Project Type**: Library, in the existing workspace crate `crates/mbr-videogen`.

**Performance Goals**:
- SC-002: a 10 s looping scene at 768 × 512, with 3 candidates, in under 2 min on a 24 GB GPU.
- The tavern run took 3 × 10 s for the pictures plus 56 s for the video, about 90 s with loading.

**Constraints**:
- No `unsafe`, pedantic clippy, docs on every public item.
- Existing requests behave as before (SC-006).
- The loop blend is deterministic: integer output from a fixed formula (FR-004).

**Scale/Scope**: About 600 lines of code and tests. One new module (`compose`), one core module (`looping`), and edits to `types`, `error`, `mem`, `testkit`, `local`.

## Constitution Check

| Principle | Check |
|---|---|
| I. Agnostic core + adapters | **Pass.** Duration, loop and `ClipPlan` are in the core. `Scene` is written against the two ports only and works with any adapter. Nothing in `compose` names a model. |
| II. One line, one file | **Pass.** `compose` is one feature, documented in the README, `llms.md` and the guide. The README gets a scene example. |
| III. Strictly linted | **Pass.** Same lint set. The new error variants keep `#[non_exhaustive]`. |
| IV. Test-first, deterministic | **Pass.** The blend, the plan maths, candidate choice, progress order and cancellation all have CPU tests written before the code. The conformance suite gains a looping check. |
| V. Observability | **Pass.** A `videogen.scene` span carries the phase, candidates, chosen index and outcome, and never the descriptions. |

There are no violations.

## Project Structure

### Documentation (this feature)

```text
specs/024-video-scene/
├── spec.md
├── plan.md            # this file
├── research.md        # decisions R1–R7
├── data-model.md      # ClipPlan, Scene, SceneClip, SceneProgress
├── quickstart.md      # how to check it works
├── contracts/rust-api.md
└── tasks.md           # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-videogen/
├── Cargo.toml                 # compose feature; mbr-imagegen dep without default features
├── src/
│   ├── lib.rs                 # re-exports, compose module
│   ├── types.rs               # with_duration, with_loop, plan(), GeneratedClip::duration()
│   ├── error.rs               # Refused, TooLong
│   ├── looping.rs             # NEW: ClipPlan, crossfade_loop (core, pure)
│   ├── mem.rs                 # honours the plan
│   ├── testkit.rs             # loops_to_length; in conformance
│   ├── compose.rs             # NEW (feature compose): Scene, SceneClip, SceneProgress
│   └── local/
│       ├── settings.rs        # long_clips(); frames from the plan
│       ├── pipeline.rs        # cross-fade before encoding
│       └── worker.rs          # builder long_clips()
├── tests/
│   ├── looping.rs             # NEW: CPU tests for plan + blend + mem
│   ├── scene.rs               # NEW: CPU tests for Scene with fakes
│   └── local_gpu.rs           # + tavern scene test (ignored)
├── README.md  llms.md
docs/guides/videogen-local.md  # scenes section
Makefile                       # VIDEOGEN_CPU gains compose
CHANGELOG.md
```

**Structure Decision**: everything stays in `crates/mbr-videogen`. Scenes need both ports, and the video crate already depends on the image crate (for `GpuLock`). A new crate for one builder would add a crate for one consumer.

## Phasing (for /speckit-tasks)

1. **Core looping (US1).** `ClipPlan`, `crossfade_loop`, request options, errors, `mem`, `testkit`, then `local`, then `long_clips`.
2. **Scenes (US2, US3).** The manifest change, then `Scene` with candidates and chooser.
3. **Progress, cancellation and errors (US4).**
4. **Polish.** Docs, llms, CHANGELOG, a GPU tavern test (one GPU window, message ThunderForge first), the full gate, and the removal of `examples/zz_tavern.rs`.

## Complexity Tracking

There are no constitution violations to justify.

## As built

The plan holds, with two additions:
- `Scene::raw_frames()`.
- `MemVideoGenerator::max_frames` and `requests()`.

SC-003 was amended to mean the 90th percentile; see `test-ledger.md`. GPU results: the tavern scene takes 98–102 s, gives 241 frames (10.04 s), and its seam is at the 69th percentile.
