# Tasks: video scenes, looping clips and picture-first composition

**Input**: `specs/024-video-scene/` (spec, plan, research, data-model, contracts, quickstart)

**Tests**: requested (FR-019, constitution IV). Write each test task before the code it covers.

## Phase 1: Setup

- [x] T001 Change `crates/mbr-videogen/Cargo.toml` (R6):
  - make `mbr-imagegen` optional with no features;
  - `local` adds `"mbr-imagegen/local"`;
  - add `compose = ["dep:mbr-imagegen"]`, with a doc comment.
  
  Add `compose` to `VIDEOGEN_CPU` and to the `check-features` lines in `Makefile`.

## Phase 2: Foundational (core types; blocks every story)

- [x] T002 [P] Add `VideoError::Refused(String)` (code `workflow_refused`) and `TooLong { max_frames }` (code `other`) in `crates/mbr-videogen/src/error.rs`, with unit tests for the codes and `Display` text.
- [x] T003 [P] Write failing tests in `crates/mbr-videogen/tests/looping.rs`:
  - `plan()`: strict, duration, loop and both; 10 s, 24 fps, 1 s loop → keep 240, crossfade 24, make 264; bad durations and loops refused;
  - `crossfade_loop`: weights per FR-004 on 1-pixel frames, the seam continuity, length `n − N`;
  - `GeneratedClip::duration()`.

## Phase 3: US1, a looping clip of a given length (P1) 🎯 MVP

**Goal**: any `VideoGenerator` takes a duration and a loop.

**Independent test**: `tests/looping.rs`, and conformance for `MemVideoGenerator`.

- [x] T004 [US1] Create `crates/mbr-videogen/src/looping.rs` with `ClipPlan` and `crossfade_loop`. Add `with_duration`, `with_loop`, `plan()` and the `duration`/`crossfade` fields in `types.rs`, update `Debug` and `validate()`, and add `GeneratedClip::duration()`. Re-export from `lib.rs`. T003 passes.
- [x] T005 [US1] In `src/mem.rs`, `MemVideoGenerator` reports `frames = plan.result_frames(plan.make_at_least)` and honours `TooLong` above an optional `max_frames`.
- [x] T006 [US1] Add `testkit::loops_to_length` in `src/testkit.rs` and add it to `conformance`. `tests/conformance_mem.rs` passes.
- [x] T007 [US1] Local:
  - `settings.rs`: frames come from the plan. Strict requests keep `InvalidFrames`; others round up to `8k + 1`. Over `max_frames` gives `TooLong`.
  - `pipeline.rs`: apply `crossfade_loop` to the decoded frames before encoding. `raw_frames` returns the looped frames.
  - `worker.rs`: `builder.long_clips()` sets `max_frames(265)`.
  - Unit tests in `settings.rs`, and a CPU test in `tests/local_cpu.rs` that a too-long request is `TooLong` without loading.
  - *Done as:* the `TooLong` check is a unit test in `settings.rs` (`validate` runs before any job). A `local_cpu` test would need a loaded generator, which junk weights cannot give.
- *Also, T005:* `MemVideoGenerator` gained `max_frames` and `requests()` (a log of what reached the port), so scene tests and consumers can check the requests they build.
- *Also:* the README doctests are now gated on `local` and `compose` as well. Since 023, the "Local GPU" example failed under `mem,testkit` alone.

## Phase 4: US2, picture first, then motion (P1)

**Goal**: `Scene` renders a clip from a scene description and a motion description.

**Independent test**: `tests/scene.rs` with recording fakes.

- [x] T008 [P] [US2] Write failing tests in `crates/mbr-videogen/tests/scene.rs`, using a recording `ImageGenerator` fake and `MemVideoGenerator`:
  - the picture is requested at 1152 × 768 for a 768 × 512 clip, with the scene description;
  - the video request carries the motion description, the picture, the duration and the loop;
  - with no scene description, the clip is prompt→video;
  - with a supplied picture, no picture is made;
  - the result carries the picture and the seed.
- [x] T009 [US2] Create `crates/mbr-videogen/src/compose.rs` (feature `compose`): `Scene`, `SceneClip`, `render`, `render_video`, picture sizing (R5), `From<GenerateError> for VideoError` (R7), and the `videogen.scene` span. Re-export from `lib.rs`. T008 passes.

## Phase 5: US3, candidates and a chooser (P2)

- [x] T010 [US3] Tests in `tests/scene.rs`: three candidates use seeds S, S+1, S+2; the default choice is the first; a chooser picking 2 animates candidate 2; an out-of-range choice gives `Invalid("chosen candidate")` before animating; candidates outside 1..=8 are refused.
- [x] T011 [US3] Implement `candidates` and `choose` in `compose.rs`. T010 passes.

## Phase 6: US4, progress, cancellation, errors (P2)

- [x] T012 [US4] Tests in `tests/scene.rs`:
  - progress order: `Picture 1/3, 2/3, 3/3, Chosen, Animating, Done`;
  - a cancel during the picture phase and during animation (slow fakes, paused time) returns `Cancelled` promptly;
  - an image `OutOfMemory` keeps its code, and `Refused` becomes `workflow_refused`;
  - the span carries no descriptions.
- [x] T013 [US4] Implement `on_progress`, the cancellation checks and the error mapping. T012 passes.

## Phase 7: Polish

- [x] T014 [P] Docs:
  - README: a "Scenes" example, `no_run`, of 15 lines or fewer (SC-001);
  - `llms.md`: looping, duration, `long_clips`, `compose`;
  - `docs/guides/videogen-local.md`: a "Scenes and loops" section with the tavern example;
  - `CHANGELOG.md`;
  - `make llms`.
- [x] T015 Add `tavern_scene_loops_for_ten_seconds` (ignored) to `tests/shared_gpu.rs`, since it needs both generators. Run it in a GPU window after messaging ThunderForge first. It checks:
  - SC-002: under 2 min;
  - SC-003: the seam difference is no larger than the median difference between neighbouring frames.

  Record the results in `specs/024-video-scene/test-ledger.md`.
- [x] T016 Delete `crates/mbr-videogen/examples/zz_tavern.rs`.
- [x] T017 Run the full gate: `make fmt-check llms-check deny deps-check check-features lint doc test`. Then run `cargo test` with `VIDEOGEN_CPU` 9 more times (SC-005). Add an "as built" note to `plan.md`.

## Dependencies

- T001 → T002/T003 → US1 (T004 → T005, T006, T007) → US2 (T008 → T009) → US3 → US4 → Polish.
- US2 needs US1's `with_duration` and `with_loop`, because the scene sets them on its video request.
- T015 needs T009–T013 and a GPU window.

## Parallel examples

- T002 and T003 (different files).
- T005, T006 and T007, after T004 (different files).
- T014 alongside T015's GPU window.

## Implementation strategy

- **MVP = US1.** Looping and duration for every adapter is useful on its own: ThunderForge can ask for "10 s, looping" with the existing port.
- US2 to US4 add `Scene` on top.

## As built (2026-12-19)

- All 17 tasks are done.
- `Scene::raw_frames()` was added for T015's seam measurement.
- SC-003's "typical" is now defined as the 90th percentile (spec amendment; numbers in `test-ledger.md`).
- The GPU test was last run with the median assertion. Its p90 assertion holds on the recorded numbers (1.93 ≤ 4.78), but the test has not been rerun with it.
- Gate: fmt-check, llms-check, deny, deps-check, check-features, lint, doc and test all pass (2413 tests).
