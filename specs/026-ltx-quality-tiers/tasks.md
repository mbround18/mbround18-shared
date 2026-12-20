# Tasks: LTX quality tiers

**Input**: `specs/026-ltx-quality-tiers/` (spec, plan, research R1–R8, data-model, contracts/api.md, quickstart)

**Tests**: The constitution requires test-first, so CPU tests come before the code they cover. GPU tests are `#[ignore]`, and run only in a GPU window agreed with ThunderForge.

## Phase 1: Setup

- [x] T001 Bring spike 025's committed work onto this branch: cherry-pick the `025-video-model-spike` commits that aren't on `main` into `026-ltx-quality-tiers`, as signed commits that record their origin, under `specs/025-video-model-spike/`. This is the owner's decision to fold 025 into 026.

## Phase 2: Foundational (blocks every story)

- [x] T002 [P] Write failing tests for the core tier type in `crates/mbr-videogen/tests/tiers.rs`:
  - `VideoTier::as_str` and `FromStr` round-trip ("draft", "preview", "final"), and an unknown name is `Invalid("tier")`;
  - `VideoRequest::with_tier` sets the field, and `validate()` ignores it;
  - `Debug` on the request prints the tier.
- [x] T003 Add `VideoTier` to `crates/mbr-videogen/src/types.rs`. It is `#[non_exhaustive]`, `Copy`, with `as_str`, `Display` and `FromStr`.
  - Add `VideoRequest.tier: Option<VideoTier>` and `with_tier`.
  - Add `GeneratedClip.tier: Option<VideoTier>` and `GeneratedClip.model: String`, both shown in `Debug`.
  - Add `VideoGeneratorInfo.tier: Option<VideoTier>`.
  - Re-export from `src/lib.rs`, and update every struct literal: `src/mem.rs`, `src/local/pipeline.rs`, `src/local/worker.rs`, `tests/looping.rs`.
- [x] T004 [P] Write failing tests in `crates/mbr-imagegen/src/local/weights.rs` (unit tests):
  - every byte `0x00..=0xff` decodes to the F8E4M3FN value: bias 7, subnormals at e=0, `0x7f`/`0xff` NaN, no infinities;
  - `load_tensors` refuses an `F8_E4M3` tensor with `BadWeights`;
  - `load_tensors_raw_fp8` keeps one as `u8` with the stored bytes, using a tiny safetensors fixture written in the test.
- [x] T005 In `crates/mbr-imagegen/src/local/weights.rs` and `convert.rs`:
  - recognise `F8_E4M3` (size 1);
  - add `pub fn f8e4m3_value(u8) -> f32` and `pub fn load_tensors_raw_fp8(...)` (re-exported in `local::parts`);
  - make `load_tensors` refuse fp8 rather than mis-convert.
  - Docs on every pub item.

**Checkpoint**: `cargo nextest run -p mbr-videogen --features mem,testkit,compose` and `-p mbr-imagegen --features local` pass, with every existing test unchanged apart from the new literal fields.

## Phase 3: User Story 1, rendering with the 13B (P1)

**Goal**: A generator built for the final tier renders with the 13B from the official fp8 file.

**Independent test**: On the GPU, `final_tier_renders_in_time`: 121 frames at 768 × 512 in under 90 s, with `describe()` naming the 13B.

- [x] T006 [P] [US1] Write failing tests in `crates/mbr-videogen/src/local/ltx/config.rs`. `ltxv_098_13b_distilled()` matches the 2B preset except for attention head dim 128, cross-attention 4096 and 48 layers, with the same sigmas and VAE.
- [x] T007 [US1] Add `ltxv_098_13b_distilled()` to `crates/mbr-videogen/src/local/ltx/config.rs`, from the spike's preset.
- [x] T008 [P] [US1] Write failing CPU tests in `crates/mbr-videogen/src/local/ltx/transformer.rs`:
  - a `Linear` built from a `u8` weight plus the table gives the same output as one built from the bf16 values those bytes decode to;
  - an fp8 tensor that isn't a linear weight is `BadWeights` naming it.
- [x] T009 [US1] In `crates/mbr-videogen/src/local/ltx/transformer.rs`, give the local `Linear` an optional fp8 table. Build it from a set of fp8 paths passed to `Transformer::new`, which replaces the spike's global `Mutex`, and convert per layer in `forward`.
- [x] T010 [US1] Add `crates/mbr-videogen/src/local/variant.rs` with crate-private `Variant { Ltx2b, Ltx13b }`, holding:
  - model name, file, licence, preset, decode tiling (13B: 12, 2, 4, 3) and missing-file label;
  - `resolve(tier) -> (Variant, steps)`, with `PREVIEW_STEPS` set provisionally to 4 (R6) in one place.
  - Add pub consts `MODEL_2B`, `MODEL_13B`, `WEIGHTS_FILE_13B` and `PREVIEW_STEPS` in `local/mod.rs`. `MODEL` becomes a deprecated alias of `MODEL_2B`.
- [x] T011 [US1] In `crates/mbr-videogen/src/local/ltx/weights.rs`:
  - `ModelFiles::locate(dir, variant)` finds the weights file for that variant;
  - `load_models` uses `load_tensors_raw_fp8` and passes the fp8 paths to `build_models`;
  - add unit tests that `locate` reports the 13B's missing label.
- [x] T012 [US1] In `crates/mbr-videogen/src/local/pipeline.rs`:
  - `Models` keeps T5 and the encoding cache;
  - it holds one variant's device models, with that variant's preset, steps and decode tiling;
  - remove the hard-coded `DecodeTiling::default()`;
  - `GeneratedClip.tier` and `.model` are set from the job.
- [x] T013 [US1] In `crates/mbr-videogen/src/local/worker.rs`:
  - `LocalVideoGeneratorBuilder::tier(VideoTier)` (default Draft); `build()` locates and loads the default tier's variant;
  - `describe()` reports that variant's model, licence and fingerprint, plus `tier`;
  - the `videogen.generate` span records `tier` and `model`; the load span records `model` and `reason`.
- [x] T014 [US1] Add the ignored `final_tier_renders_in_time` to `crates/mbr-videogen/tests/shared_gpu.rs`. It asserts 121 frames, `clip.model == MODEL_13B`, and render under 90 s once loaded.

**Checkpoint**: CPU tests pass. The GPU test waits for a window.

## Phase 4: User Story 2, previews and finals on one card (P1)

**Goal**: Per-request overrides switch models inside one worker, and generators share the card through `GpuLock`.

**Independent test**: `tiers_share_one_card` on the GPU, plus the CPU switch-logic tests.

- [x] T015 [P] [US2] *(Covered differently: the switch decision lives in `Models::device_models`, which needs a device, so it is exercised by `tiers_share_one_card` on the GPU. The refusal for a missing model is checked by `locate_requires_only_the_asked_for_model`, and the per-tier limits by the settings tests.)* Write failing CPU tests in `crates/mbr-videogen/src/local/worker.rs` (unit, no device), for the switch decision:
  - same variant: run;
  - other variant: release then load;
  - a missing file for the requested variant: `Refused`, with the loaded models untouched.
- [x] T016 [US2] In `crates/mbr-videogen/src/local/worker.rs`, the worker resolves the job's tier (request override, or the generator default) to a variant.
  - If the loaded variant differs, it releases the device models and loads the requested one, inside the job, so inside the lock.
  - A failed switch leaves nothing loaded and returns the job's error.
  - Per-tier limits are checked in `settings.validate` before submit.
- [x] T017 [US2] Add `ModelFiles` availability per variant, checked at build time with metadata only. A request for a missing variant gets `VideoError::Refused("the 13B weights are not installed")` before any GPU work.
- [x] T018 [US2] Add the ignored `tiers_share_one_card` to `crates/mbr-videogen/tests/shared_gpu.rs`. On one Exclusive `GpuLock` it runs: draft, a Z-Image still, preview, final, then a draft override on a final-tier generator. All five succeed, each clip reports its tier and model, and the preview is at most 70 % of the final's time (SC-003, SC-007).

## Phase 5: User Story 3, choosing a tier without the internals (P2)

**Goal**: `mem`, `testkit` and `Scene` speak in tiers.

**Independent test**: `tests/tiers.rs` passes with `mem` for every default tier and every override.

- [x] T019 [P] [US3] Write failing tests in `crates/mbr-videogen/tests/tiers.rs`:
  - `MemVideoGenerator::tier(t)` reports `info.tier == Some(t)`;
  - clips carry the resolved tier and `model == "mem"`;
  - `tier_max_frames` limits only that tier;
  - `testkit::run_happy_path` passes for each default tier;
  - `Scene::tier(Final)` sends `tier = Some(Final)` on every clip request (via `requests()`).
- [x] T020 [US3] In `crates/mbr-videogen/src/mem.rs`, add `tier`, `tier_max_frames` and provenance.
- [x] T021 [US3] In `crates/mbr-videogen/src/testkit.rs`, when `describe().tier` is `Some`, check that the default tier and each override are reported on the clip.
- [x] T022 [US3] In `crates/mbr-videogen/src/compose.rs`, add `Scene::tier`, which passes the tier to each clip request. Document it.

## Phase 6: Spike 025 results into the defaults

- [x] T023 *(Done from chunk 4: `PREVIEW_STEPS` stays 4 and the 13B limits stay 768 × 512 and 121 frames, both as measured; the owner relaxed SC-007 to 70 %.)* After chunk 3, set `PREVIEW_STEPS` and the 13B's measured limits in `crates/mbr-videogen/src/local/variant.rs` from the ledger.
  - Record the preview-vs-final SSIM in the guide (FR-010).
  - If neither fewer steps nor a smaller size keeps the shot, keep the cheapest setting and say so plainly in the docs.

## Phase 7: Polish

- [x] T024 [P] Add a "Quality tiers" section to `docs/guides/videogen-local.md` covering:
  - the three tiers, the files and where to get them (official Lightricks only, with the SHA-256);
  - measured speed and memory;
  - the preview-then-final pattern, including that a text-only draft doesn't predict the final shot while an image-anchored one does;
  - per-request overrides and the cost of switching models.
- [x] T025 [P] Update the README tiers example (a doctest, gated like the existing ones), `crates/mbr-videogen/llms.md` (`make llms`), and `CHANGELOG.md`. The CHANGELOG lists Added (tiers, 13B) and Changed (the new public fields).
- [x] T026 Write `specs/025-video-model-spike/recommendation.md` and finish its ledger: chunks 2 and 3, the labelled-review note, a Wan port estimate, and the decision.
- [x] T027 Gates: `make fmt-check llms-check lint doc check-features deps-check deny test`, then the videogen CPU suite. Run `make test-gpu` (the 026 tests) in an agreed GPU window.
- [x] T028 Archive the spike patch to `~/development/spikes/025/spike-code.patch`. Remove the `mbround18-crates-025-spike` worktree and the `025-spike-code` branch, and run `make clean-house`.

## Dependencies

- **Setup and foundations:** T001 first. T002→T003, and T004→T005; those two chains can run in parallel.
- **US1:** T006→T007 and T008→T009 can run in parallel. Then T010→T011→T012→T013→T014.
- **US2:** needs US1's T010–T013, then T015→T016→T017→T018.
- **US3:** needs only T003 (core), so T019→T020/T021/T022 can run alongside US1 and US2.
- **Defaults:** T023 needs spike chunk 3. T024–T028 come last.

## Implementation strategy

The MVP is Phase 2 plus US1: a 13B final tier that renders. US2 brings the owner's preview and final pipeline on one card. US3 is the polish that makes tiers easy to use with no GPU.
