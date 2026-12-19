# Implementation Plan: mbr-videogen, local video generation alongside imagegen

**Branch**: `023-videogen-ltx` | **Date**: 2026-12-18 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/023-videogen-ltx/spec.md`, the 2026-12-18 spike (`spike.md`), and the planning probes recorded in `research.md`.

## Summary

Add a new crate, `mbr-videogen`, made of three parts:

- **Core**: a video port shaped like the image port (`VideoGenerator`, `VideoRequest`, `GeneratedClip`, and `VideoError` with the image codes), plus `MemVideoGenerator` and a conformance testkit. It needs no GPU.
- **`LocalVideoGenerator`**: runs LTX-Video 0.9.8 2B distilled in-process.
  - The LTX code is ported from `candle-video` onto crates.io candle 0.11.1 (R1). A probe showed the whole library type-checks against it with no changes.
  - It adds image→video through per-token timesteps (R4).
  - The quantised T5 text encoder stays on the CPU, loaded, with encodings cached (R2).
  - Clips are encoded as H.264 MP4 in pure Rust (R3). A probe measured 41 dB at 1.5 MB in 2 s for the spike's clip, on par with libx264.
- **`GpuLock`**, added to `mbr-imagegen`: lets the image and video generators share one 24 GB card. In `Exclusive` mode, each generator unloads the other's models before loading its own (R7).

## Technical Context

**Language/Version**: Rust, edition 2024, MSRV 1.99.1. New dependencies need 1.85/1.86.

**Primary Dependencies**:
- `candle-core`, `candle-nn`, `candle-transformers` 0.11.1 (optional, `local`), through the workspace entries 022 added.
- `rusty_h264-encoder` and `rusty_h264-common` `=0.17.x`, with default features off and `std` + `asm`.
- `muxide` 0.5, with default features off.
- `tokenizers` 0.23, `image` 0.25, `half`, `rand_chacha`, `lru`.
- `mbr-imagegen` (feature `local`) under `local`.
- `mbr-health`, `bytes`, `tokio`, `tokio-util`, `tracing`, `thiserror`, `sha2`.
- Dev-dependency: `rusty_h264-decoder`.

**Storage**: Model files on local disk, read-only. Nothing is written at run time.

**Testing**:
- CPU tests in CI: core conformance against mem, validation, frame rules, crop and resize, tile layout, `GpuLock` residency with fake releasers, an MP4 round-trip through `rusty_h264-decoder`, the error-code table, and the SC-007 leak test.
- `#[ignore]` GPU tests run through `make test-gpu`, which is extended from 022.

**Target Platform**: Linux x86_64 with an NVIDIA GPU (≥ 24 GB, compute capability ≥ 8.0) for `local-cuda`. The core, `mem`, `testkit` and `local` build on any platform.

**Project Type**: Library: one new crate, plus small additions to `mbr-imagegen`.

**Performance Goals**:
- SC-001: 97 frames at 768 × 512 in < 20 s and < 18 GB with models loaded. The spike measured 11.6 s and 15.8 GB.
- SC-002: image→video meets the same bounds, with first-frame MAE ≤ 8.
- Encoding adds about 2 s on the CPU (R3).

**Constraints**:
- `#![forbid(unsafe_code)]`.
- No network at run time.
- No default features.
- No C or C++ in the build (FR-012).
- Deterministic offline tests.
- The model licence is documented (FR-013, FR-021).

**Scale/Scope**:
- One model, one clip at a time per generator.
- About 6k ported lines (transformer, VAE, scheduler, T5 encoder) and about 1.5k new lines (port, pipeline, conditioning, encoder, lock).
- About 300 lines added to `mbr-imagegen` (`parts`, `GpuLock`, `release`).

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | Pass | The port and its types depend on no ML or vendor crate. LTX is an adapter behind `local`. Like `mbr-imagegen` (spec 019), core and adapters share one crate, split by features. |
| I. In-memory reference adapter | Pass | `MemVideoGenerator` (`mem`) returns a fixed, real MP4, with failure switches. It is the reference for the conformance suite and for ThunderForge's job flow (SC-003). |
| I. A new crate needs a reason | Pass | R5: a different port, a large model port and an encoder dependency that image-only consumers shouldn't compile, and a core that needs no GPU code. |
| II. One-line adoption, docs | Pass | The crate README and `lib.rs` carry a `mem` wiring example (doctest) and a `local` `no_run` example. Also: `llms.md`, `docs/guides/videogen-local.md` (licence, revenue threshold, use restrictions, GPUs, files, timings), the root README crate table, and `make llms`. |
| II. Builder-first | Pass | `LocalVideoGenerator::builder(model_dir)` with defaults (7 steps, 768 × 512, 97 frames, cache 32, auto bitrate); `VideoRequest::new(...)`; `GpuLock::new(Residency::Exclusive)`. |
| III. `forbid(unsafe_code)` | Pass | The ported code drops the mmap `unsafe` for 022's safe loader (R1). The encoder's SIMD `unsafe` stays inside a dependency crate with an audited inventory (R3). |
| III. Lints, `thiserror`, `#[non_exhaustive]` | Pass | `VideoError` and `Residency` are `#[non_exhaustive]`. Ported code is brought up to pedantic/nursery clippy; any lint allows are local and commented, never crate-wide. |
| III. Minimal default features | Pass | `default = []`. The encoder and muxer default features are turned off (R3: one would install a global allocator, the other pulls in a CLI). |
| III. Runtime toggles are config | Pass | Steps, sizes, frames, bitrate, cache and residency are runtime settings. Features only select hardware. |
| IV. Conformance suite per adapter | Pass | `testkit::conformance` runs against mem in CI and against `LocalVideoGenerator` in the GPU tests. |
| IV. Deterministic tests | Pass | Noise is seeded on the CPU (R8), the encoder is deterministic, and the lock tests use fake releasers with no sleeps (bounded waits use a paused tokio clock). |
| IV. `cargo test --workspace --all-features` offline | **Deviation (same as 022)** | `--all-features` would enable `local-cuda`. `mbr-videogen` joins `mbr-imagegen` in the Makefile's explicit CPU-safe feature pass. See Complexity Tracking. |
| V. Tracing, health | Pass | Spans `videogen.generate`, `videogen.local.load` and `videogen.encode`; `debug` events per step and per decode tile; `HealthCheck` named `videogen`. No description, path or image bytes appear in any event (SC-007). |

**Post-design re-check (after Phase 1)**: unchanged. The contract (`contracts/rust-api.md`) adds a crate and two `mbr-imagegen` items, `parts` and `release`/`gpu_lock`, with no breaking change. The only deviation is the one 022 already recorded.

## Project Structure

### Documentation (this feature)

```text
specs/023-videogen-ltx/
├── plan.md              # this file
├── spike.md             # 2026-12-18 LTX spike
├── research.md          # Phase 0 (R1–R10)
├── data-model.md        # Phase 1
├── quickstart.md        # Phase 1
├── contracts/
│   └── rust-api.md      # public API of mbr-videogen and the mbr-imagegen additions
├── checklists/
│   └── requirements.md
├── upstream-candle.md   # written during implementation (R10)
├── test-ledger.md       # GPU results (written in the GPU window)
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-videogen/
├── Cargo.toml                 # features: mem, testkit, local, local-cuda, local-flash-attn
├── README.md  llms.md  NOTICE # NOTICE: Apache-2.0 attribution for code from candle-video (and diffusers)
├── src/
│   ├── lib.rs                 # port, DynVideoGenerator, HealthCheck, re-exports
│   ├── types.rs               # VideoRequest, GeneratedClip, VideoGeneratorInfo
│   ├── error.rs               # VideoError, code table
│   ├── mem.rs                 # MemVideoGenerator (+ fixtures/mem-9f-64.mp4)
│   ├── testkit.rs             # conformance suite
│   └── local/
│       ├── mod.rs             # LocalVideoGenerator, builder, VideoGenerator impl, release
│       ├── settings.rs        # limits, frame rule, nearest_frame_counts (pure)
│       ├── input.rs           # decode, centre-crop and resize the input picture (pure, CPU)
│       ├── encode.rs          # RGB → I420, rusty_h264 + muxide, byte cap (CPU)
│       ├── worker.rs          # owning thread, jobs, cancellation, GpuLock guard, release/reload
│       ├── pipeline.rs        # T5 encode + cache, noise, denoise loop, conditioning, decode
│       └── ltx/               # ported from candle-video c2d209b (Apache-2.0 headers kept)
│           ├── mod.rs
│           ├── config.rs      # 0.9.8 2B distilled preset only
│           ├── transformer.rs # + per-token timesteps (R4)
│           ├── vae.rs         # causal conv via 2D convs; spatial/temporal tiling (R9)
│           ├── scheduler.rs
│           ├── t5.rs          # quantised T5 encoder over GGUF (llama.cpp names)
│           └── weights.rs     # unified safetensors names → modules, via mbr-imagegen parts
└── tests/
    ├── conformance_mem.rs
    ├── local_cpu.rs           # validation, frames, crop, tiles, encoder round-trip, codes, SC-007 leak test
    └── local_gpu.rs           # #[ignore]: SC-001/002/005, determinism, cancel, OOM, browser files

crates/mbr-imagegen/src/local/
├── parts.rs                   # new: GpuLock, Residency, re-exports of shared pieces
├── generator.rs               # + gpu_lock(), release(), lazy reload
└── (weights, errors, tiles, pipeline: items made pub(crate) → pub via parts)

Cargo.toml                     # workspace member + dependency entries
Makefile                       # VIDEOGEN_CPU pass in test/lint/doc; check-features lines; test-gpu runs both crates
deny.toml                      # no change expected (licences already allowed)
docs/guides/videogen-local.md  # new guide
README.md  llms.txt  llms-full.txt  CHANGELOG.md
```

**Structure Decision**: a new crate, `crates/mbr-videogen` (R5), whose core has no ML dependency. The LTX adapter lives under `local/`. Shared GPU machinery stays in `mbr-imagegen` and is exposed through `local::parts` rather than copied, so the two generators agree on loading, error mapping and the GPU lock.

## Phasing (for /speckit-tasks)

1. **Port core (US3, P1, no GPU)**: types, error, mem, testkit, `DynVideoGenerator`, docs skeleton. ThunderForge can start on SC-003 as soon as this lands.
2. **`mbr-imagegen` parts and `GpuLock` (US4 prerequisites)**: CPU tests with fake releasers; `release()` and lazy reload for `LocalGenerator`.
3. **CPU-safe local pieces**: settings, frame rule, input crop, encoder and round-trip test, tile layout, the LTX port compiling on the CPU, and weight-name mapping tested on a fixture.
4. **Prompt→video (US2)**: pipeline and worker; a GPU window for SC-001, determinism, cancel and OOM.
5. **Image→video (US1)**: per-token timesteps and conditioning; a GPU window for SC-002 and the MAE threshold.
6. **Shared GPU (US4)**: `Exclusive` residency across both generators; a GPU window for SC-005.
7. **Polish**: guide, llms, CHANGELOG, `upstream-candle.md`, browser check (SC-004), ledger.

Each GPU window needs a message to the ThunderForge session first, as in 022.

## As built (2026-12-18)

- **Flash attention in the LTX port.** The plan assumed `candle-transformers/flash-attn` would be enough. The port has its own attention, though, so `local-flash-attn` now also enables a direct optional `candle-flash-attn` dependency (0.11.1, already in the tree through candle-transformers). The unmasked self-attention uses it; the masked cross-attention to the text stays chunked. Without it a 97-frame clip took 21.9 s and failed SC-001; with it, 13.3 s.
- **`release()` keeps T5.** For the video generator, `release()` drops only the transformer and the VAE. The CPU-side T5 encoder and its encoding cache stay, which cut the shared-GPU round trip from 56 s to 37 s. The image generator's `release()` is unchanged.
- **Phase timings.** `videogen.local.phase` debug events (`text`, `reload`, `denoise`, `decode`, `encode`, with `ms`) were added for the ledger.
- **SC-005's test** lives in its own binary, `tests/shared_gpu.rs`. It needs no extra dev-dependency.
- **The out-of-memory test** uses 1216 × 704 × 257, because 768 × 512 × 257 fits on a 24 GB card.
- **Measured** (see `test-ledger.md`):
  - SC-001: 13.3 s and 16.9 GB;
  - SC-002: first-frame MAE 4.72;
  - SC-005: peak 22.9 GB, no `OutOfMemory`.
- **Open:**
  - T5 takes 16.8 s for a new description (T044);
  - the browser check is the owner's (T042).

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|---|---|---|
| `make test`/`lint`/`doc` exclude `mbr-videogen` from `--all-features` and test it with an explicit CPU-safe feature list | `local-cuda`/`local-flash-attn` need the CUDA toolkit and a ~45 min kernel build | Same reasoning as 022, which already set up this split for `mbr-imagegen`; this adds a second line, `VIDEOGEN_CPU`. |
| About 6k lines ported from `candle-video` instead of depending on it | It pins a git fork of candle (banned), uses `unsafe` mmap, and is not on crates.io | A git dependency breaks `deny.toml` and puts two candle versions in one build; waiting for upstream blocks the feature. The port compiles unchanged against crates.io candle (R1); `upstream-candle.md` proposes upstreaming it (R10). |
| `mbr-imagegen::local::parts` makes internal pieces public | The video generator must share loading, error mapping and the GPU lock with the image generator | Copying them into `mbr-videogen` duplicates about 600 lines and lets them drift; a new shared crate adds a crate for one consumer. `parts` is documented as a building block, not an end-user API. |
