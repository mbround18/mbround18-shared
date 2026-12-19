# Tasks: mbr-videogen, local video generation alongside imagegen

**Input**: [plan.md](plan.md), [spec.md](spec.md), [spike.md](spike.md), [research.md](research.md), [data-model.md](data-model.md), [contracts/rust-api.md](contracts/rust-api.md), [quickstart.md](quickstart.md)

How to read this list:
- Tests come first in each phase (Constitution IV).
- `[P]` marks tasks that touch different files and can run in parallel.
- Paths are relative to `crates/mbr-videogen/` unless they start with `crates/` or name a root file.
- Port sources live in `~/development/spikes/candle-video/src/models/ltx_video/` (commit `c2d209b`, Apache-2.0). Read them and adapt them; keep their notices.
- Every GPU task needs a GPU window, agreed by message with the ThunderForge session first, as in 022.

The three P1 stories are ordered by dependency:
- **US3** (the port and its fake) needs nothing else, and unblocks ThunderForge.
- **US2** (prompt→video) builds the pipeline.
- **US1** (image→video) extends that pipeline.

## Phase 1: Setup

- [x] T001 Add the crate and its dependencies.
  - Create `crates/mbr-videogen/Cargo.toml`: workspace package fields, `[lints] workspace = true`, `#![forbid(unsafe_code)]` in `src/lib.rs`.
  - Features: `default = []`, `mem`, `testkit`, `local`, `local-cuda = ["local", "mbr-imagegen/local-cuda", "candle-core/cuda", "candle-nn/cuda", "candle-transformers/cuda"]`, `local-flash-attn = ["local-cuda", "mbr-imagegen/local-flash-attn", "candle-transformers/flash-attn"]`.
  - Add to the root `Cargo.toml` `[workspace.dependencies]`:
    - `rusty_h264-encoder = { version = "=0.17.4", default-features = false, features = ["std", "asm"] }`
    - `rusty_h264-common = { version = "=0.17.4", default-features = false, features = ["std"] }`
    - `muxide = { version = "0.5", default-features = false }`
    - dev-dependency `rusty_h264-decoder` with the same version and features.
  - Add the crate to the workspace `members`.
  - Run `cargo deny check`. Record any hit for the owner; never add an exception.
  - Confirm `cargo tree -p mbr-videogen -e normal --features local -i rusty_alloc` finds nothing. Research R3: the encoder's default `global-alloc` must stay off.
- [x] T002 Extend the root `Makefile` the way 022 did:
  - Add `VIDEOGEN_CPU := -p mbr-videogen --locked --features mem,testkit,local`.
  - `test`, `lint`, `doc` and `test-integration` add `--exclude mbr-videogen` to their `--all-features` pass, plus a second pass with `$(VIDEOGEN_CPU)`.
  - `check-features` gains `cargo check --locked -p mbr-videogen` with no features, `--features mem`, `--features testkit`, and `--features local`.
  - `test-gpu` also runs `cargo test -p mbr-videogen --release --features local-flash-attn,mem,testkit -- --ignored --test-threads=1`.
  - Its help line names `MBR_VIDEOGEN_MODEL_DIR`.
- [x] T003 Check MSRV: `cargo +1.99.1 check -p mbr-videogen --features mem,testkit,local`. If it fails, stop and report the Rust version needed; never change `rust-toolchain.toml`.
- [x] T004 Create the module skeleton from plan "Source Code". `cargo check -p mbr-videogen` must pass with no features and with each feature alone.
  - `src/{lib,types,error,mem,testkit}.rs`
  - `src/local/{mod,settings,input,encode,worker,pipeline}.rs`
  - `src/local/ltx/{mod,config,transformer,vae,scheduler,t5,weights}.rs`
  - `NOTICE`: Apache-2.0 attribution to FerrisMind `candle-video` and to Hugging Face `diffusers`, which `candle-video` follows.

## Phase 2: Foundational (shared GPU pieces in `mbr-imagegen`; GPU-free)

- [x] T005 [P] Tests in `crates/mbr-imagegen/tests/local_cpu.rs` for `GpuLock` (data-model "GpuLock"), with fake releasers that record calls and a paused tokio clock. Each case:
  - `try` acquire while held → `Busy`.
  - `with_wait(2s)` acquires when freed at 1 s, and gives `Busy` at 2 s.
  - The guard releases on drop even after a panic in the holder.
  - `Shared` never calls a releaser.
  - `Exclusive`: A acquires then drops, B acquires → A's releaser is called once, before B's guard is returned; A again → B's releaser is called.
  - The same generator acquiring twice in a row calls no releaser.
  - The invariant "at most one resident while held" holds over 1,000 random interleavings from a seeded RNG.
- [x] T006 Implement `crates/mbr-imagegen/src/local/parts.rs` until T005 passes. Contents:
  - `GpuLock` (Clone, `Arc` inside), `Residency { Shared, Exclusive }` `#[non_exhaustive]`, `with_wait`.
  - Releaser registration (`register(id, Box<dyn Fn() -> Result<(), LoadError> + Send + Sync>)`).
  - The `pub use` re-exports named in `contracts/rust-api.md`: `load_tensors`, `fingerprint`, `open_device`, `map_device_error`, `is_device_loss`, `TileLayout`, `noise`. Change their visibility from `pub(crate)` to `pub`, with docs.
  - Export `parts` from `crates/mbr-imagegen/src/local/mod.rs`.
- [x] T007 [P] Tests in `crates/mbr-imagegen/tests/local_cpu.rs` for `LocalGeneratorBuilder::gpu_lock` and `LocalGenerator::release`, using the existing CPU fixtures and no models:
  - `release()` before build-time failure paths returns cleanly.
  - A generator built with a lock that another holder keeps returns `GenerateError::Busy` from `generate` within 100 ms.
- [x] T008 Implement the `mbr-imagegen` side until T007 passes.
  - Add `gpu_lock()` to the builder.
  - In `generator.rs`, the worker owns `Option<Models>`. A `Job::Release` drops them and acknowledges; the next `Generate` or `Upscale` reloads lazily inside the request, mapping load errors to `Unreachable`.
  - `submit()` takes the `GpuLock` guard (if set) before the busy guard, and moves it into the job.
  - Register the releaser at build time.
  - Behaviour without a lock is unchanged: the existing tests pass untouched.
  - *Done as:* the lock tests live in `tests/gpu_lock.rs` (`local_cpu.rs` needs `upscale` and installs a global subscriber); the generator cases are unit tests in `generator.rs`. Registration is `GpuLock::join(releaser) -> GpuMember` (see contract). `submit()` takes its own busy flag first, so a second call to a running generator is `Busy` without touching the lock. A failed reload maps `Cancelled` and out-of-memory to their own codes, anything else to `Unreachable`.
  - Add a CHANGELOG `[Unreleased]` "Added" line for `mbr-imagegen`.

**Checkpoint**: `make test lint doc` pass on a machine without a GPU, and `mbr-imagegen`'s existing tests are unchanged.

## Phase 3: US3, the video port and an in-memory fake (P1) — MVP for ThunderForge

**Goal**: a video port shaped like the image port, with the same error codes, plus `MemVideoGenerator` and a conformance suite. No GPU code.

**Independent test**: `cargo test -p mbr-videogen --features mem,testkit` passes the conformance suite against `MemVideoGenerator`.

- [x] T009 [P] [US3] Tests in `tests/local_cpu.rs` (feature-free part) for `VideoRequest::validate`:
  - Rejects `width == 0`, `height == 0`, `frames == 0`, `fps == 0`, `fps > 60` and `max_bytes == 0` with `VideoError::Invalid(<field>)`.
  - Builder defaults are `fps` 24, no seed, empty negative prompt and run label.
  - `Debug` of a request containing marker strings for prompt, negative prompt and an image shows none of them; the image appears as its length only.
- [x] T010 [P] [US3] Test in `tests/local_cpu.rs`: for every `VideoError` variant the `code()` equals the corresponding `mbr_imagegen::GenerateError::code()` (research R6 table, data-model "VideoError"). `InvalidFrames { requested: 100, below: 97, above: 105 }` displays "frame count 100 is not valid; use 97 or 105". The test uses `mbr-imagegen` as a dev-dependency.
- [x] T011 [US3] Implement `src/types.rs`, `src/error.rs` and the port in `src/lib.rs` until T009–T010 pass, exactly per `contracts/rust-api.md`:
  - `VideoGenerator` with RPITIT `Send` futures;
  - `VideoGeneratorDyn` with a blanket impl;
  - `DynVideoGenerator`, with `impl mbr_health::HealthCheck` named `videogen` that reports `Down` with the error code;
  - `GeneratedClip`, `VideoGeneratorInfo`, `Result`, and a re-export of `CancellationToken`.
- [x] T012 [P] [US3] Write the conformance suite in `src/testkit.rs` (feature `testkit`). Each check:
  - `describe()` is stable across calls.
  - `health()` succeeds on a healthy generator.
  - `generate` returns `content_type == "video/mp4"`, `bytes` non-empty and no larger than `max_bytes`, `frames`/`width`/`height` echoing the request, and the given `seed` echoed.
  - `max_bytes` smaller than the clip → `BadOutput` with no bytes.
  - Cancelling 20 ms into a slow generate returns `Cancelled` within 100 ms.
- [x] T013 [P] [US3] Create the fixture `src/fixtures/mem-9f-64.mp4`: 9 frames of 64 × 64 at 24 fps, generated once by an `#[ignore]`d test, `write_mem_fixture` in `tests/local_cpu.rs` (feature `local`), using `encode_mp4` from T021. Until T034 lands, a placeholder test asserts the file starts with an MP4 `ftyp` box.
- [x] T014 [US3] Implement `MemVideoGenerator` in `src/mem.rs` (feature `mem`) per the contract:
  - returns `include_bytes!` of the fixture, with `frames: 9`, `width`/`height: 64`, `fps: 24`, and the request's seed or 0;
  - `delay` honours cancellation (`tokio::select!`);
  - `fail_with`, `unhealthy`, `calls`.
- [x] T015 [US3] Test `tests/conformance_mem.rs`: run `testkit::conformance` against `MemVideoGenerator`, plus a `fail_with` case for each error code.
- [x] T016 [US3] Write the crate `README.md` and `src/lib.rs` doc header with a `mem` wiring example (doctest gate `cfg(all(doctest, mem))`, mirroring `mbr-imagegen`'s `ReadmeDoctests`). Write `llms.md`. Add the crate to the root `README.md` crate table and run `make llms`.

*Done as:* the encoder (`encode_mp4`, the encode half of T018 and T021) was pulled forward so T013's fixture is a real clip from the start; the PSNR check runs as a unit test in `encode.rs` on the Annex-B stream, since the decoder reads Annex-B and the MP4 holds length-prefixed samples. The testkit mirrors `mbr-imagegen`'s: individual checks, `run_happy_path`, and `conformance(make)` running it on a fresh generator. `VideoRequest` keeps `raw_frames` as a public field set by `with_raw_frames()`. The root README gets a pointer line (it has no Rust crate table; `llms.txt` lists crates and is regenerated).

**Checkpoint**: ThunderForge can build its video job flow against `MemVideoGenerator` (SC-003). This phase alone can ship as a release.

## Phase 4: US2, a clip from a description (P1)

**Goal**: `LocalVideoGenerator` makes prompt→video clips as H.264 MP4.

**Independent test**: a 97-frame 768 × 512 clip from a description, in < 20 s and < 18 GB (SC-001).

### CPU-safe pieces (tests first)

- [x] T017 [P] [US2] Tests in `tests/local_cpu.rs` for `src/local/settings.rs`:
  - `nearest_frame_counts(n)`: 100 → (97, 105); 97 → (97, 97); 1 → (9, 9); 8 → (9, 9).
  - Valid counts are `8n + 1` with `9 ≤ frames ≤ max_frames`, default 97. 105 is rejected at the default, with `InvalidFrames { requested: 105, below: 97, above: 97 }`.
  - Sizes must be multiples of 32, each side ≥ 256, and `width × height ≤ max_pixels`, default 393 216. 768 × 512, 512 × 768 and 512 × 512 pass; 800 × 512, 768 × 224 and 1024 × 512 fail with `Invalid("size")`.
  - The builder rejects a `max_frames` that is not `8n + 1`.
- [x] T018 [P] [US2] Tests in `tests/local_cpu.rs` for `src/local/encode.rs` (`encode_mp4`, research R3):
  - Input: 9 synthetic 256 × 256 frames (a moving gradient, deterministic) at 24 fps and 500 kb/s.
  - The output starts with an `ftyp` box, and `moov` comes before `mdat` (fast-start).
  - Decoding with `rusty_h264-decoder` gives 9 frames at ≥ 35 dB mean luma PSNR against the inputs' I420.
  - The same input twice gives identical bytes.
  - `max_bytes` 1 → `BadOutput`, no bytes.
  - The encoder's empty outputs are skipped, not passed to `muxide`. Checked by a unit test on the internal `push_access_unit` with an empty slice.
- [x] T019 [P] [US2] Tests in `tests/local_cpu.rs` for decode tiling (research R9, via `mbr_imagegen::local::parts::TileLayout` plus a temporal layout in `src/local/ltx/vae.rs`):
  - At the default maximum (768 × 512 × 97, latent 24 × 16 × 13), the layout is one tile.
  - At 1216 × 704 × 97 with `decode_tile` set, the tiles cover every latent position, overlaps blend to weight 1 within 1e-6, and temporal chunks keep the causal overlap.
- [x] T020 [P] [US2] Tests in `tests/local_cpu.rs` for `src/local/ltx/weights.rs` on a tiny fixture safetensors whose tensor names mimic the unified file's prefixes (`model.diffusion_model.*`, `vae.*`): names map to the transformer and VAE `VarBuilder` prefixes the port expects. A missing VAE tensor gives `LoadError::BadWeights` naming the tensor, not a path. Also `ModelFiles::locate` on a directory missing `text_encoder_gguf/tokenizer.json` → `LoadError::MissingFile("tokenizer")`.
- [x] T021 [US2] Implement `src/local/settings.rs` and `src/local/encode.rs` until T017–T018 pass.
  - **Settings** per data-model "Local generator settings".
  - **Encoding** follows research R3:
    - RGB8 → I420 using BT.601 limited range, the conversion the probe used;
    - `rusty_h264-encoder` `Preset::Balanced`;
    - `bitrate` defaults to `0.3 × w × h × 24`;
    - `gop_size` 48;
    - `framerate = fps`;
    - mux with `muxide` H.264 and `with_fast_start(true)`;
    - check the byte cap as bytes are written.

### Port (compiles and is tested on the CPU)

- [x] T022 [US2] Port the LTX modules into `src/local/ltx/` from `candle-video` (R1). Keep each file's Apache-2.0 header, plus a line "Adapted from candle-video c2d209b".
  - `config.rs`: only the 0.9.8 2B distilled preset. That includes the timesteps 1000, 979, 959, 938, 918, 703, 99, `decode_timestep` 0.05 and `decode_noise_scale` 0.025.
  - `transformer.rs`, `vae.rs` (including `LtxVideoCausalConv3d` and tiling), `scheduler.rs`, and `t5.rs` from `quantized_t5_encoder.rs`.
  - Replace `VarBuilder::from_mmaped_safetensors` with `mbr_imagegen::local::parts::load_tensors` plus `VarBuilder::from_tensors`.
  - Load the GGUF through `candle_core::quantized::gguf_file` from a `File`, with no mmap.
  - Drop SVD, wgpu, vulkan and anything outside the preset.
  - Bring the code up to the workspace clippy lints. Allows are local, commented, and never crate-wide.
  - `cargo clippy -p mbr-videogen --features local -- -D warnings` passes.
- [x] T023 [US2] Implement `src/local/ltx/weights.rs` (`ModelFiles::locate`, prefix mapping, fingerprint through `parts::fingerprint`) until T019 (temporal part) and T020 pass.
- [x] T024 [P] [US2] Add a CPU smoke test in `tests/local_cpu.rs`: build the transformer and the VAE from a random-initialised `VarBuilder` at a toy config (2 layers, small dims, from `config.rs` test helpers). Run one forward pass on a 9-frame 64 × 64 latent; it returns the right shapes and no NaN. This proves the port runs on stock candle without a GPU.

*Port done as:* a background agent ported T019 (temporal), T020, T022–T024, T031 and the transformer half of T032. Its tests are in `tests/ltx_cpu.rs`, and `ltx` is a `#[doc(hidden)] pub mod` so they can reach it. Header-only checks against the real checkpoint found every tensor present with the right shape: 941 used, plus 3 unused `per_channel_statistics` entries.
- Encoder mid block: it uses `layers_per_block[-1]` resnets, as diffusers and the checkpoint do, where candle-video had one fewer.
- Timesteps stay f32 (979.4, not 979).
- Attention runs in 1024-query chunks; there is no flash-attn path for LTX yet, so `local-flash-attn` does not speed it up (follow-up).
- Temporal tiling drops each later chunk's *first* decoded frame, where diffusers drops its last. To review in the first GPU window if a clip ever decodes in more than one chunk; the 768 × 512 × 97 default is one piece.
- The single-piece rule is "fits in `chunk + 1` latent frames".

### Pipeline and generator

- [x] T025 [P] [US2] Tests in `tests/local_cpu.rs` for the generator without models:
  - `builder` on a missing directory → `LoadError::MissingFile("transformer weights")`;
  - an already-cancelled token → `LoadError::Cancelled`;
  - neither touches a device.
  - **SC-007 leak test** (as 022's): plant `MARKER-DIR-…` in the model path, plus marker prompts. No error message, `Debug` or tracing event, captured by a global subscriber, contains them.
  - *Done as:* `tests/leak_cpu.rs` (its own file, for the global subscriber); it also covers `LoadError::Invalid("max_frames")` (T017's builder rule, a new `mbr-imagegen` variant).
- [x] T026 [US2] Implement `src/local/pipeline.rs` for prompt→video:
  - **T5**: kept loaded on the CPU, plus the encoding LRU keyed by SHA-256 of description and negative description (R2). Tokenize at most 128 tokens, emitting a warn event on truncation with no text in it.
  - **Noise**: seeded ChaCha8 on the CPU (R8).
  - **Denoising**: the distilled timesteps, checking cancellation before every step, with `debug` events on `videogen.step`.
  - **Decode**: through the tile layout, checking cancellation per tile; decode timestep and noise from the preset.
  - **Output**: frames to RGB8, then `encode_mp4`.
  - **Errors**: device errors through `parts::map_device_error`, then to `VideoError`.
- [x] T027 [US2] Implement `src/local/worker.rs` and `src/local/mod.rs`, mirroring 022's `generator.rs`:
  - a thread named `videogen-local` owning the device and an `Option<Models>`;
  - jobs `Generate` and `Release`; the busy guard; the `GpuLock` guard, taken first;
  - `submit` with a child token and `select!` on cancellation, so cancel returns in ≤ 100 ms;
  - `device.synchronize()` after an error; `release()` and lazy reload;
  - `describe()` returns adapter `local-ltx`, model `ltx-video-0.9.8-2b-distilled`, licence `LTXV Open Weights License 0.X`, and fingerprint `sha256:…` (FR-013);
  - spans `videogen.generate` and `videogen.local.load`, and span `videogen.encode` around encoding.
  - T025 must pass.
- [x] T028 [US2] GPU tests (`#[ignore]`) in `tests/local_gpu.rs`. They read `MBR_VIDEOGEN_MODEL_DIR`, skip with a message when it is unset, share one `OnceLock` generator, and sample memory with `nvidia-smi` (copy the sampler from `crates/mbr-imagegen/tests/local_gpu.rs`). Each test:
  - `testkit::conformance` against `LocalVideoGenerator`;
  - after a warm-up clip: 97 frames at 768 × 512 from the spike's fox description, in < 20 s with peak < 18 GB including the desktop (SC-001); 97 frames, `video/mp4`; ffprobe reports `h264`;
  - the same seed twice gives identical bytes (FR-010);
  - cancel after step 2 gives `Cancelled` before step 3 completes, and the next request succeeds;
  - `max_frames(257)` with 257 frames gives `OutOfMemory`, and the next request succeeds (FR-014);
  - T5 encode-only time is printed as `LEDGER t5_encode_s=` (R2).
  - Clips go to `target/videogen-gpu/t2v-768x512.mp4`.
- [x] T029 [US2] Run `make test-gpu` in a GPU window (message ThunderForge first) and record the results in `specs/023-videogen-ltx/test-ledger.md`. If `t5_encode_s > 10`, add a follow-up task for R2's GPU-per-request mode and tell the owner.

**Checkpoint**: prompt→video works end to end on the GPU, and everything else still passes in CI.

## Phase 5: US1, animate an existing picture (P1)

**Goal**: image→video, whose first frame matches the input picture.

**Independent test**: animate 022's 1024 reference picture at 768 × 512 × 97. The first-frame MAE must be ≤ 8, within SC-001's bounds (SC-002).

- [x] T030 [P] [US1] Tests in `tests/local_cpu.rs` for `src/local/input.rs`:
  - a 1024 × 1024 PNG is centre-cropped to 3:2, then resized (Lanczos3) to 768 × 512;
  - a 512 × 768 JPEG targeted at 512 × 768 is resized only;
  - a 200 × 600 picture (short side < 256) → `Invalid("input picture")`;
  - bytes that are not a picture → `BadOutput("input is not a picture")` with no bytes echoed;
  - the output is deterministic.
- [x] T031 [P] [US1] Test in `tests/local_cpu.rs` for per-token timesteps (R4) on the toy transformer from T024:
  - Passing a `[B, N]` timestep tensor equal to the scalar everywhere gives the same output as the scalar `[B]` path, within 1e-5.
  - Passing 0 for the first latent frame's tokens changes only those tokens' modulation. Check by perturbing a timestep and diffing which outputs move.
- [x] T032 [US1] Implement `src/local/input.rs` until T030 passes. Extend `src/local/ltx/transformer.rs` to accept `[B, N]` timesteps in the time embedding, the blocks' scale/shift and the final modulation (R4) until T031 passes; prompt→video passes the broadcast form.
- [x] T033 [US1] Implement conditioning in `src/local/pipeline.rs` (R4):
  - VAE-encode the prepared picture as one latent frame at frame 0;
  - the conditioning mask, and the per-token timestep `t · (1 − mask)`;
  - `image_cond_noise_scale` noise seeded with `seed + 1` (confirm the value against the LTX 0.9.8 distilled reference config, and record it in `data-model.md`);
  - restore the conditioned tokens after every scheduler step.
  - A request with `image: Some` uses this path, and `GeneratedClip.width`/`height` report the size used.
- [x] T034 [US1] GPU tests (`#[ignore]`) in `tests/local_gpu.rs`:
  - image→video of `crates/mbr-imagegen`'s 1024 reference picture (from `target/imagegen-gpu/gen-1024-9.png`, regenerated if absent) at 768 × 512 × 97: within SC-001's bounds; first-frame MAE against the resized input printed as `LEDGER i2v_first_frame_mae=` and asserted ≤ 8 (SC-002);
  - same input and seed twice → identical bytes (US1-3);
  - a 1024 × 1024 input → the clip reports 768 × 512 (US1-2).
  - Write `target/videogen-gpu/i2v-768x512.mp4`.
- [x] T035 [US1] Run the US1 GPU tests in a GPU window and add the results to `test-ledger.md`. If MAE ≤ 8 cannot be met, record the measured value and ask the owner before changing SC-002.

**Checkpoint**: both P1 generation paths work on the GPU.

## Phase 6: US4, share the GPU with image generation (P2)

**Goal**: both local generators in one process on one 24 GB card, with no out-of-memory failure.

**Independent test**: 20 interleaved image and video requests under `Residency::Exclusive` all complete or return `Busy`, and none fail with `OutOfMemory` (SC-005).

- [x] T036 [P] [US4] Test in `tests/local_cpu.rs` (no models): a `LocalVideoGenerator` built with a `GpuLock` that a fake holder keeps returns `Busy` within 100 ms. With `with_wait(1s)` and the holder dropping at 500 ms, it proceeds to model loading, failing on the missing fixture model as expected.
- [x] T037 [US4] GPU test (`#[ignore]`) in `tests/local_gpu.rs`, which needs both `MBR_IMAGEGEN_MODEL_DIR` and `MBR_VIDEOGEN_MODEL_DIR` (`mbr-imagegen` with `local-flash-attn` as a dev-dependency):
  - one `GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(120))` shared by both generators;
  - 20 requests alternating image 1024² and video 768 × 512 × 49, submitted from two tasks;
  - each completes or is `Busy`, with no `OutOfMemory` (SC-005);
  - peak memory stays < 23 GB including the desktop;
  - each switch's reload time is printed as `LEDGER switch_to_image_s=` / `switch_to_video_s=`.
  - *Done as:* its own binary, `tests/shared_gpu.rs`, run by `make test-gpu`, so the video tests' shared generator holds no memory during it. `mbr-imagegen`'s `local` comes through the normal dependency, so no extra dev-dependency was needed.
- [x] T038 [US4] Run T037 in a GPU window and add the results to `test-ledger.md`.

## Phase 7: Polish and cross-cutting

- [x] T039 [P] Write `docs/guides/videogen-local.md`, then link it from `docs/guides/README.md` and `llms.md`. It covers (FR-021):
  - the LTXV Open Weights License 0.X, its $10M annual-revenue threshold, and that its use restrictions (Attachment A) must be passed on to users;
  - supported GPUs and the model files and where to get them;
  - features, and the flash-attn build cache;
  - measured timings from the ledger;
  - the `GpuLock` residency trade-off and the switch costs;
  - what `fps` re-timing means;
  - a `local` wiring example (`no_run`).
- [x] T040 [P] Write `specs/023-videogen-ltx/upstream-candle.md` (R10): a proposal to add LTX-Video to `candle-transformers`, with per-token timesteps, for the owner to send if they choose. Add a one-paragraph note for `rusty_h264` about the empty first output in constant-QP mode. Send nothing.
- [x] T041 [P] Update `CHANGELOG.md` `[Unreleased]` (Added: `mbr-videogen`, `mbr-imagegen::local::parts`, `GpuLock`, `release`). Update `llms.md` and regenerate `llms.txt` and `llms-full.txt` with `make llms`. Add the README "Local GPU" example in `no_run` form.
- [ ] T042 Browser check (SC-004): open `target/videogen-gpu/t2v-768x512.mp4` and `i2v-768x512.mp4` in the current Chrome, Firefox and Safari, or ask the owner to check Safari on their Apple device. Record the versions and results in `test-ledger.md`.
- [x] T043 Run the full gate once on the combined branch: `make fmt-check llms-check deny deps-check check-features lint doc test`. Run `make test` a further 9 times for `mbr-videogen` only, `cargo test $(VIDEOGEN_CPU)` (SC-006: 10 identical runs). Then update `plan.md` with an "as built" note on anything that changed.
- [x] T044 [US2] Cut the T5 text-encoder time below 10 s for a new description (measured 16.8 s on the CPU in T029, against the 10 s threshold). Try a Q4_K_M quant, more matmul threads, or encoding on the GPU between jobs. Measure with `LEDGER t5_encode_s=`.
  - *Done as:* parallel row-chunk dequantisation and trimmed encodes: 16.8 s → 8.8 s for a 34-token description, with output identical to before. `QMatMul` was 0.66 s but moved embeddings to a cosine of 0.52 and was rejected. See the 2026-12-19 section of `test-ledger.md`.

## Dependencies

- **Setup** (T001–T004) → **Foundational** (T005–T008) → the stories.
- **US3** (T009–T016) needs only Setup. The `mem` fixture (T013) is finalised after T021's encoder exists; until then the placeholder test holds.
- **US2** (T017–T029) needs Foundational (`parts`, `GpuLock`) and US3's types.
- **US1** (T030–T035) needs US2's pipeline, port and generator.
- **US4** (T036–T038) needs Foundational, US2, and `mbr-imagegen`'s lock support (T008).
- **Polish** (T039–T043) needs the stories it documents.
- **GPU windows**: T029, T035 and T038 can share one window if all their code is ready. T042 needs the clips from T029 and T035.

## Parallel examples

- **Setup**: T003 runs while T004 is written.
- **Foundational**: T005 and T007 (tests) in parallel; then T006, then T008.
- **US3**: T009, T010, T012 and T013 in parallel; then T011, T014, T015, T016.
- **US2**: T017–T020 and T024–T025 tests in parallel. Then T021, then T022 (the large port) next to T023. Then T026 → T027 → T028.
- **US1**: T030 and T031 in parallel; then T032 → T033 → T034.
- **Polish**: T039, T040 and T041 in parallel.

## Implementation strategy

1. **MVP (US3)**: Setup + Phase 3. That ships the port, the fake and conformance, which unblocks ThunderForge's job flow with no GPU (SC-003). It can be released on its own.
2. **Foundational + US2**: prompt→video on the local GPU, checked against SC-001.
3. **US1**: image→video, checked against SC-002.
4. **US4**: sharing the GPU, checked against SC-005.
5. **Polish**: guide, upstream write-up, browsers, full gate.

Commit after each task or each tight group, with signed commits. Push only when the owner asks.
