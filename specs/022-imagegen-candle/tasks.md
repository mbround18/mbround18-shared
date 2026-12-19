# Tasks: mbr-imagegen local GPU generator and tiled upscaler

**Input**: [plan.md](plan.md), [spec.md](spec.md), [research.md](research.md), [data-model.md](data-model.md), [contracts/rust-api.md](contracts/rust-api.md), [quickstart.md](quickstart.md)

Tests come first in each phase (Constitution IV). `[P]` marks tasks that touch different files and can run in parallel. Paths are relative to `crates/mbr-imagegen/` unless they start at the repo root. Spike code to consult (not copy wholesale) is in `~/development/spikes/candle/candle-examples/examples/{z_image,z_upscale,st_bf16}/main.rs`.

## Phase 1: Setup

- [x] T001 Check MSRV (research R13): in a scratch branch add `candle-core`/`candle-nn`/`candle-transformers` 0.11.1 (default features off) and run `cargo +1.99.1 check -p mbr-imagegen --features local`. If it fails, stop and report the required Rust version to the owner; do not change `rust-toolchain.toml`.
- [x] T002 Add the optional dependencies and features from `contracts/rust-api.md` to `Cargo.toml` and the root `Cargo.toml` `[workspace.dependencies]`: `candle-core`, `candle-nn`, `candle-transformers`, `candle-flash-attn` (0.11.1), `tokenizers` 0.23 (`default-features = false, features = ["fancy-regex"]`), `image` 0.25 (`default-features = false, features = ["png", "jpeg"]`), `safetensors` 0.8, `half`, `rand_chacha`; features `local`, `local-cuda`, `local-flash-attn`, `upscale`, none default. Run `cargo deny check` and record any licence or advisory hit for the owner rather than adding exceptions.
- [x] T003 Split the root `Makefile` per plan Complexity Tracking: `test`, `lint` and `doc` run `$(CARGO_FLAGS) --all-features --exclude mbr-imagegen` and then `-p mbr-imagegen --locked --features comfyui,mem,testkit,local,upscale`; add `test-gpu` (`cargo test -p mbr-imagegen --release --features local-flash-attn,upscale,mem,testkit -- --ignored --test-threads=1`) with a help line naming `MBR_IMAGEGEN_MODEL_DIR` and `CANDLE_FLASH_ATTN_BUILD_DIR`. Check `.github/workflows/ci.yml` and the Forgejo workflow call these targets and need no change.
- [x] T004 Create the module skeleton from plan "Source Code": `src/local/{mod,settings,weights,convert,worker,tiles,schedule,pipeline,errors}.rs`, `src/local/zimage/mod.rs`, `src/upscale.rs`, gated `#[cfg(feature = "local")]` / `#[cfg(feature = "upscale")]` in `src/lib.rs`; `cargo check -p mbr-imagegen --features local,upscale` and with no features both pass.

## Phase 2: Foundational (pure pieces every story needs; all GPU-free)

- [x] T005 [P] Tests in `tests/local_cpu.rs` for size validation (data-model "Size validation"): accepts `width % 16 == 0 && height % 16 == 0` with `256 <= width, height <= max_size`; rejects 1000, 255, 1296 at `max_size` 1280, and non-square valid sizes pass; failure is `GenerateError::Invalid("size")`.
- [x] T006 [P] Tests in `tests/local_cpu.rs` for `tiles.rs`: for every extent in {64, 96, 128, 160, 256, 512, 1024} latent px and (tile, overlap) in {(64,16), (96,16), (128,32)}, tiles stay inside the extent, cover every pixel, the last tile on each axis is flush with the edge, every pixel's summed weight is > 0, and normalised weights sum to 1 within 1e-6; an extent smaller than the tile yields one tile.
- [x] T007 [P] Tests in `tests/local_cpu.rs` for `schedule.rs`: sigmas for 9 steps at the 1024-tile shift match the spike's values (0.335 at entry 6, 0.446 at entry 5, 0.557 at entry 4, 0.668 at entry 3, ±0.002); `RefineStrength::{Light, Medium, Strong}` map to entry steps 6, 5, 4; `EntryStep(n)` with `n == 0` or `n >= steps` is rejected.
- [x] T008 [P] Tests in `tests/local_cpu.rs` for `weights.rs` and `convert.rs` on a new fixture `tests/fixtures/tiny.safetensors` (three small f32 tensors, written by a test helper): the reader returns names, shapes and values; reading never holds more than one tensor's bytes (assert via the reader's reported peak buffer); `convert_to_bf16` writes a valid safetensors file whose tensors equal `half::bf16::from_f32` of the inputs; fingerprint (data-model "Model fingerprint") is stable across runs and changes when one byte of a header changes.
- [x] T009 [P] Tests in `tests/local_cpu.rs` for `errors.rs`: a candle error carrying `CUDA_ERROR_OUT_OF_MEMORY` maps to `GenerateError::OutOfMemory`; other device errors map to `Unreachable`; `LoadError::MissingFile` names the part (e.g. `"transformer weights"`) and its `Display`/`Debug` contain no path (plant a marker directory name).
- [x] T010 Implement `src/local/settings.rs` (`LocalSettings`, `TextEncoderMode`, size validation), `src/local/tiles.rs`, `src/local/schedule.rs`, `src/local/errors.rs` (`LoadError` `#[non_exhaustive]`, `thiserror`) until T005–T007 and T009 pass.
- [x] T011 Implement `src/local/weights.rs` (safe reader per research R3: 8-byte header length, JSON header via `safetensors`, `FileExt::read_exact_at` per tensor, `Tensor::from_raw_buffer` on the target device, cast to bf16, `VarBuilder::from_tensors`; fingerprint per R11) and `src/local/convert.rs` (streaming writer per R12) plus `examples/convert_bf16.rs`, until T008 passes.

**Checkpoint**: `make test lint doc` pass on a machine without a GPU.

## Phase 3: US1, generate pictures in-process on a local GPU (P1) — MVP

- [x] T012 [P] [US1] GPU tests (`#[ignore]`) in `tests/local_gpu.rs`, reading `MBR_IMAGEGEN_MODEL_DIR` and skipping with a message when unset: run the `testkit` conformance suite against `LocalGenerator`; 1024 × 6 steps ≤ 10 s and × 9 steps ≤ 13 s after a warm-up picture, peak device memory < 21 GB total (SC-001, sampled with `nvidia-smi` or the CUDA memory API); cold build from the bf16 copy < 20 s (SC-002); same seed twice gives identical bytes (FR-010); 768 × 1280 non-square works; a second concurrent `generate` returns `Busy` while the first succeeds; cancel after step 2 returns `Cancelled` before step 3 finishes, 10 of 10 (SC-006); write outputs to `target/imagegen-gpu/`.
- [x] T013 [P] [US1] CPU test in `tests/local_cpu.rs`: `LocalGenerator::builder` on a directory missing `transformer/` fails with `LoadError::MissingFile("transformer weights")`, and with an already-cancelled token fails with `LoadError::Cancelled`, without touching a device.
- [x] T014 [US1] Vendor `candle-transformers` 0.11.1 `src/models/z_image/transformer.rs` into `src/local/zimage/transformer.rs` with its licence notice in `src/local/zimage/NOTICE`; apply the mask skip from `upstream-candle.md` (noise refiner `None`; context refiner and main layers `None` unless the caption mask has padding); route the flash call to `candle_flash_attn::flash_attn` under `#[cfg(feature = "local-flash-attn")]`; add `// TODO(upstream): candle z_image mask skip` at the top. No `unsafe`.
- [x] T015 [US1] Implement `src/local/worker.rs`: one OS thread owns the device and models; jobs over a channel with oneshot replies; a busy guard (`AtomicBool` swapped in a drop guard) returning `GenerateError::Busy` at once; worker states `Loading → Ready ⇄ Busy`, `→ Failed` on device loss (data-model "Worker states"); the job's tensors dropped before replying.
- [x] T016 [US1] Implement `src/local/pipeline.rs`: text encoding with `TextEncoderMode` and the LRU encoding cache keyed by SHA-256 of the description (research R9; default 32, 0 disables); truncation to the encoder limit with the `imagegen.local.truncated` warn event (no text); CPU-seeded `ChaCha8Rng` noise moved to the device (R7); the denoise loop checking the token before each step with `imagegen.local.step` debug events; tiled decode with `decode_tile` 64 and a quarter overlap; PNG encode under `max_bytes` (`BadOutput` when over).
- [x] T017 [US1] Implement `src/local/mod.rs`: `LocalGenerator`, `LocalGeneratorBuilder` (defaults `steps` 9, `max_size` 1280, `PerRequest`, cache 32, device 0), `build()` running the load on the worker thread inside span `imagegen.local.load`, and `impl ImageGenerator` (`describe`: adapter `"local-zimage"`, model label `"z-image-turbo"`, fingerprint; `health` without generating; `generate` validating size first, then the worker). Re-export from `src/lib.rs` under `local`.
- [x] T018 [US1] Run `make test-gpu` on the owner's RTX 3090 Ti after messaging the ThunderForge session for a GPU window; record timings and peak memory in `specs/022-imagegen-candle/test-ledger.md`.

**Checkpoint**: US1 complete; ThunderForge could switch its worker to `LocalGenerator`.

## Phase 4: US2, fail clearly when the GPU runs out of memory (P1)

- [x] T019 [P] [US2] GPU tests (`#[ignore]`) in `tests/local_gpu.rs`: with `max_size` raised to 2048, a 2048 × 2048 request (or a 1280 request while a helper holds 8 GB of device memory) returns `OutOfMemory` and the next 768 request succeeds; 50 mixed requests (512/768/1024/1280, 6 and 9 steps) all succeed and held device memory after each stays ≤ the value after the first 1280 request plus 256 MB (SC-004).
- [x] T020 [US2] Make the worker scope every per-request tensor inside the job, call `device.synchronize()` after an error, and map OOM through `errors.rs`; add a `Failed` transition when the device reports loss so `health` returns `Unreachable` (FR-014, FR-015).
- [x] T021 [US2] Run the US2 GPU tests in the owner's GPU window; add the results to `test-ledger.md`.

## Phase 5: US3, upscale any picture to 4K or 8K (P2)

- [x] T022 [P] [US3] CPU tests in `tests/local_cpu.rs` for `UpscaleRequest` validation (data-model): target larger than the input on both sides, multiples of 16, `<= max_upscale_size` (default 8192), aspect within 1 % of the input's; stage plan doubles at most per stage and lands on the target (1024 → 4096 gives [2048, 4096]; 1024 → 3072 gives [2048, 3072]); undecodable input bytes give `BadOutput`.
- [x] T023 [P] [US3] GPU tests (`#[ignore]`) in `tests/local_gpu.rs`: 1024 → 4096 at `Medium` < 4 min and 1024 → 8192 < 15 min with peak device memory < 23 GB (SC-005); cancel during the second stage returns within one tile; save outputs and 1024-px crops across tile boundaries to `target/imagegen-gpu/` for review.
- [x] T024 [US3] Implement `src/upscale.rs`: `Upscaler` (from `LocalGenerator::upscaler()`, shares its worker and busy guard), `UpscaleRequest` and `RefineStrength` per the contract; per stage: Lanczos3 resize, tiled encode (96/16), noise to `sigma_start` with the seeded RNG (seed + stage index), MultiDiffusion denoise over 128/32 refine tiles blending velocity predictions before each scheduler step, tiled decode accumulated on the host; `refine_prompt` used for tiles when set; span `imagegen.upscale` and `imagegen.upscale.tile` debug events; token checked between tiles.
- [x] T025 [US3] Run the US3 GPU tests in the owner's GPU window; review the crops for seams and duplicated subjects; add results to `test-ledger.md`.

## Phase 6: US4, build and test without a GPU (P2)

- [x] T026 [US4] Confirm on a machine with no NVIDIA driver (or in CI): `make lint test doc` build `local` and `upscale`, run every `tests/local_cpu.rs` test, and list `tests/local_gpu.rs` tests as ignored; run `make test` 10 times and compare results (SC-007).
- [x] T027 [P] [US4] Add an SC-008 redaction test in `tests/local_cpu.rs`: plant a marker description, refine description and model directory name; drive every CPU-reachable error path (validation, missing files, bad headers, bad upscale input) with a tracing capture; assert the markers appear in no error message, `Debug` output or event.

## Phase 7: Polish and cross-cutting

- [x] T028 [P] Docs: `docs/guides/imagegen-local.md` (supported GPUs and memory budget, fetching `Tongyi-MAI/Z-Image-Turbo`, the bf16 conversion, features and the 45-minute flash-attention build with `CANDLE_FLASH_ATTN_BUILD_DIR`, presets and measured timings, the upscaler and its strengths, two generators in one process each hold their own models); `crates/mbr-imagegen/README.md` and `lib.rs` doc header get a `local` example (`no_run` doctest); `llms.md`; `make llms`.
- [x] T029 [P] `CHANGELOG.md` `Unreleased`: `mbr-imagegen` `local`, `local-cuda`, `local-flash-attn`, `upscale` features; the Makefile split and `make test-gpu`.
- [x] T030 Add `mbr-imagegen` lines to the root `Makefile` `check-features` target (no features; `local`; `local,upscale`; `comfyui,mem,testkit,local,upscale`). Full gate on the combined branch: `make fmt-check lint test doc deny deps-check llms-check check-features`; then `make gc`.
- [x] T031 Tell the owner `specs/022-imagegen-candle/upstream-candle.md` is ready to send to huggingface/candle (do not send it).

## Implementation notes

- T005–T009: the pure-piece tests live beside their code as unit tests (`src/local/*.rs`, `src/upscale.rs`), since the pieces are crate-private; `tests/local_cpu.rs` holds the SC-008 leak test (T027).
- T014: candle 0.11.1's blocks are public, so `src/local/zimage.rs` mirrors only the top-level `forward` (~110 lines) instead of vendoring the file; see research R4. Flash attention is candle's own (`candle-transformers/flash-attn`).
- T012, T019, T023: written in `tests/local_gpu.rs`; they run with `make test-gpu` in a GPU window (T018, T021, T025).

## Dependencies

- Phase 1 → Phase 2 → US1. US2 builds on US1's worker. US3 builds on US1's pipeline and worker. US4 needs Phases 1–2 and is re-checked after US3.
- GPU runs (T018, T021, T025) each need a GPU window agreed with the ThunderForge session first.

## Parallel opportunities

- T005–T009 are separate test groups in one file; write them together, then T010 and T011 in parallel.
- In US1, T012 and T013 can be written in parallel with T014.
- T022 can be written while US2 runs; T027–T029 can run in parallel at the end.

## Implementation strategy

MVP is Phases 1–3: a working `LocalGenerator` behind the port, proven on the GPU and tested on the CPU. US2 hardens it for service use. US3 adds the upscaler. Commit one task (or one test-plus-implementation pair) at a time.
