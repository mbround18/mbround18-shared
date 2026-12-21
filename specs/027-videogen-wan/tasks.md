# Tasks: Wan 2.2 adapter

**Input**: `specs/027-videogen-wan/` (spec, plan, research R1–R10, data-model, contracts/api.md, quickstart)

**Tests**: Test-first, per the constitution. CPU tests run in CI. Parity, clip and memory tests are `#[ignore]` and run only in GPU windows agreed with ThunderForge. Reference tensors are dumped by a script that lives with spike 025 (`~/development/spikes/025/`), never in the repo.

## Phase 1: Setup

- [ ] T001 Add the `wan = ["local"]` feature (plus only what Wan adds) to `crates/mbr-videogen/Cargo.toml`, with a doc comment in the features list; create `crates/mbr-videogen/src/local/wan/mod.rs` gated by `#[cfg(feature = "wan")]`; check `cargo check -p mbr-videogen --features local` compiles no `wan` module.
- [ ] T002 Check that `candle_core::pickle::read_all_with_key` reads `models_t5_umt5-xxl-enc-bf16.pth` and `Wan2.2_VAE.pth` from the spike's model directory: tensor count (246 and 200 zip entries; record the tensor counts), names and dtypes, in a throwaway example outside the repo. If it can't, switch R3 to the `Wan-AI/Wan2.2-TI2V-5B-Diffusers` safetensors and update research.md before going on.
- [ ] T003 Write the reference dump script beside the spike (`~/development/spikes/025/wan-dump/`, using the spike's official-code venv): umT5 output for a fixed prompt and the official negative prompt; one DiT forward on fixed seeded latents (768 × 512, 121 frames), timestep 500, and those embeddings; the UniPC timesteps, sigmas and one step's update; the VAE encode and decode of a fixed 9-frame 256 × 256 clip; a TI2V first-frame mask case. Save as safetensors there.

## Phase 2: Foundational (blocks every story)

- [ ] T004 [P] Write failing tests in `crates/mbr-videogen/tests/wan_cpu.rs` for frame rules: Wan accepts `4k + 1` frames from 5 to 121 and refuses others with `Invalid("frames")`; durations map to the next `4k + 1` at 24 fps; sizes must be multiples of 32; LTX's `8k + 1` behaviour is unchanged (existing tests pass).
- [ ] T005 Introduce `FamilySettings` in `crates/mbr-videogen/src/local/settings.rs` (data-model.md: "`frame_step` (LTX 8, Wan 4), `side_multiple` (LTX 32, Wan 32), `max_frames`, `max_pixels`, `default_size`") and route frame and size validation and the duration mapping through it. Make T004 pass with no change to LTX's results.
- [ ] T006 Refactor `crates/mbr-videogen/src/local/worker.rs` to be generic over a crate-private `Pipeline` trait (`load`, `release`, `render(job, cancel, progress)`), and implement it for LTX in `src/local/pipeline.rs`. Behaviour unchanged: every existing `mbr-videogen` test, including `tests/tiers.rs`, passes, and the ignored GPU tests are re-run once in a GPU window.
- [ ] T007 [P] Add `WanConfig` consts in `crates/mbr-videogen/src/local/wan/config.rs` exactly as data-model.md: "`dim` 3072, `ffn_dim` 14336, `num_heads` 24, `num_layers` 30, `in_dim` 48, `out_dim` 48, `freq_dim` 256, `text_len` 512, `eps` 1e-6; patch (1, 2, 2); VAE stride (4, 16, 16); sampling: 50 steps, shift 5.0, guidance 5.0, UniPC `bh2` order 2; frame step 4; fps 24"; plus the official negative prompt string.
- [ ] T008 Write failing tests, then implement `WanFiles` in `crates/mbr-videogen/src/local/wan/files.rs`: the expected files and SHA-256s from the spike's `wan-lfs.sha256`; a missing file and a wrong hash each give an error naming the file; DiT shards read through the index with F32 → bf16 per tensor; `.pth` files read per T002.

**Checkpoint**: settings and worker are per family; files load and verify.

## Phase 3: User Story 1 - Render a clip from a description with Wan (P1)

**Goal**: text-to-video. **Independent test**: the tavern prompt at 768 × 512, 121 frames, on the GPU, within card and RAM.

- [ ] T009 [P] [US1] Write CPU tests for the scheduler in `crates/mbr-videogen/src/local/wan/scheduler.rs` (unit tests): the shifted sigma schedule for 50 steps with shift 5.0 (first, last, monotone), timesteps, and the UniPC `bh2` order-2 update on small known tensors, checked against hand-computed values. Then implement UniPC multistep with corrector for flow matching (R7).
- [ ] T010 [P] [US1] Implement the umT5-XXL encoder in `crates/mbr-videogen/src/local/wan/umt5.rs`: relative position bias in every layer, gated-GELU FFN, RMS norm, tokenizer from `google/umt5-xxl/tokenizer.json`, padding to `text_len` 512 with the official mask handling. CPU test with a 2-layer random-weight config for shapes and mask behaviour.
- [ ] T011 [P] [US1] Implement the 3D RoPE tables in `crates/mbr-videogen/src/local/wan/transformer.rs` with CPU tests (frame, height and width splits of the head dimension as the official code; values for a 2 × 2 × 2 grid).
- [ ] T012 [US1] Implement the Wan DiT forward in `crates/mbr-videogen/src/local/wan/transformer.rs` (R5): patch embedding, time embedding and projection to 6 modulation vectors, blocks (self-attention with RMS-normalised q/k and RoPE, cross-attention, GELU-tanh FFN, `norm3`, `modulation`), head, unpatchify; CFG as a batch of two; flash attention under `local-flash-attn`, SDPA otherwise. CPU shape test with a 2-layer random config.
- [ ] T013 [US1] Implement the Wan 2.2 VAE decoder in `crates/mbr-videogen/src/local/wan/vae.rs` (R6): causal 3D convs with the official per-chunk temporal cache, 48 latent channels with the official mean and std, spatial tiles with overlap and linear blending reusing the LTX tiling helpers. CPU test: tiled and untiled decode of a tiny random config agree within 1e-4.
- [ ] T014 [US1] Implement Wan's `Pipeline` in `crates/mbr-videogen/src/local/wan/pipeline.rs`: text embedding cache (LRU, as LTX's), umT5 on the card only for uncached prompts then released (R4), seeded noise, 50 steps with cancel after each, tiled decode, frames out; optional `offload` moves the DiT off the card before decoding.
- [ ] T015 [US1] Implement `WanVideoGenerator` and its builder in `crates/mbr-videogen/src/local/wan/mod.rs` per contracts/api.md (`gpu_lock`, `tier` with only `Final` accepted, `max_pixels`, `offload`, `finish`), `describe()` with "Wan 2.2 TI2V-5B", "Apache-2.0" and the fingerprint, spans `videogen.wan.encode_text`, `videogen.wan.denoise`, `videogen.wan.decode`; re-export from `src/lib.rs` under `wan`.
- [ ] T016 [US1] Extend `MemVideoGenerator` in `crates/mbr-videogen/src/mem.rs` to stand in for Wan (frame step 4, Wan's limits and description), and run the testkit suite for it in `tests/wan_cpu.rs` (FR-011).
- [ ] T017 [US1] Add ignored parity tests in `crates/mbr-videogen/tests/wan_gpu.rs` against T003's dumps (path from `WAN_REF_DIR`): umT5, one DiT forward (relative error < 1e-2), UniPC timesteps and step (< 1e-5), VAE decode (< 1e-2). Run them in a GPU window and fix until they pass.
- [ ] T018 [US1] Add the ignored clip test `wan_text_to_video` in `tests/wan_gpu.rs`: the spike's five shots from a description at 768 × 512, 121 frames; assert 121 frames, under 6 minutes each (SC-001), and record peak VRAM and RAM (SC-002 < 20 GB). Run it; record the numbers in `specs/027-videogen-wan/quickstart.md`. If memory doesn't fit, turn `offload` on by default and record why.

**Checkpoint**: Wan renders from a description.

## Phase 4: User Story 2 - Choose between LTX and Wan in one program (P1)

**Goal**: both families on one card. **Independent test**: the four-job sequence on one lock.

- [ ] T019 [US2] Add the ignored test `shared_card_ltx_wan` in `tests/wan_gpu.rs`: LTX draft → Z-Image still → Wan clip → LTX final on one `GpuLock`; all four succeed and no two hold the card at once (SC-003).
- [ ] T020 [P] [US2] Add a CPU test in `tests/wan_cpu.rs` that the same caller code (a function taking `DynVideoGenerator`) runs against an LTX-configured and a Wan-configured `MemVideoGenerator` unchanged (SC-005).

## Phase 5: User Story 3 - Animate a still with Wan (P2)

- [ ] T021 [US3] Implement the VAE encoder in `crates/mbr-videogen/src/local/wan/vae.rs` and the TI2V first-frame path in `wan/pipeline.rs` (the still's latent replaces frame 0; that frame's per-token timestep is 0 every step), fitting stills as the LTX adapter does. CPU test of the mask and timestep layout.
- [ ] T022 [US3] Add ignored tests in `tests/wan_gpu.rs`: VAE encode parity and the TI2V mask case against T003's dumps; the five shots from their stills, asserting the first frame's SSIM against the still ≥ 0.8.

## Phase 6: User Story 4 - Wan at its native size (P3)

- [ ] T023 [US4] Add the ignored test `wan_native_size` in `tests/wan_gpu.rs`: one 1280 × 704, 121-frame clip with the desktop running; it finishes (SC-007). Tune the decode tile size for this size if needed, and record time and peaks in quickstart.md.

## Phase 7: Polish & cross-cutting

- [ ] T024 [P] Add a Wan section to `docs/guides/videogen-local.md`: when to choose Wan over LTX (spike ratings and timings), files and official sources, speed and memory from T018/T023, licence beside LTX's.
- [ ] T025 [P] Update `crates/mbr-videogen/README.md`, `llms.md` (wiring example) and `CHANGELOG.md` (`Added`), then `make llms`.
- [ ] T026 Owner rating: the five description-only clips next to the spike's official Wan clips in the gallery; average ≥ 4.0 overall (SC-004). Record in quickstart.md.
- [ ] T027 Run `cargo check -p mbr-videogen --features local` (no Wan code), the CUDA build with `wan,local-flash-attn`, and the full gate: `make fmt-check llms-check templates-check lint doc check-features deps-check deny test`.

## Dependencies

- Phase 1 → Phase 2 → US1 → US2, US3, US4 (all need US1's pipeline) → Polish.
- T006 (worker refactor) blocks T014–T015. T003's dumps block T017 and T022.
- Within US1: T009, T010, T011 in parallel; T012 after T011; T013 independent; T014 after T009–T013.

## Parallel examples

- Phase 2: T004, T007 together; T008 after T002.
- US1: scheduler (T009), umT5 (T010) and RoPE (T011) in parallel, then the DiT (T012), while the VAE (T013) proceeds alone.
- After US1: US2's CPU test (T020) and US3 (T021) in parallel.

## Implementation strategy

- **MVP:** Phases 1–2 plus US1: Wan from a description at 768 × 512, matched to the official code. That is the reason for the adapter.
- Then US2 (shared card), US3 (stills), US4 (native size), and polish with the owner's rating.
