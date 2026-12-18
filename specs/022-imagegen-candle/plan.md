# Implementation Plan: mbr-imagegen local GPU generator and tiled upscaler

**Branch**: `022-imagegen-candle` | **Date**: 2026-12-18 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/022-imagegen-candle/spec.md`

## Summary

Add two opt-in capabilities to `mbr-imagegen`: `LocalGenerator`, an in-process Z-Image-Turbo generator on a local GPU implementing the existing `ImageGenerator` port, and `Upscaler`, a tiled upscale-and-refine that takes any picture to 2K–8K. Both run on candle 0.11.1. The four changes that made the spike fast are carried into the design: fused attention (with the mask shortcut in a ~110-line mirror of the transformer's top-level `forward`; see R4), bf16 weights (with a streaming converter), tiled decode, and per-request text encoding with a cache. GPU kernels stay behind their own features so CI and `make test` keep building and testing everything else on the CPU.

## Technical Context

**Language/Version**: Rust, edition 2024, MSRV 1.99.1 (pinned; R13 checks candle builds on it)

**Primary Dependencies**: `candle-core`, `candle-nn`, `candle-transformers` 0.11.1 (optional, `local`); flash attention through `candle-transformers/flash-attn` (`local-flash-attn`); `tokenizers` 0.23 with `fancy-regex`; `image` 0.25 (`png` only); `half`; `rand_chacha`; workspace `sha2`, `lru`, `tokio`, `tokio-util`, `tracing`, `thiserror`, `bytes`

**Storage**: Model files on local disk, read-only; no runtime writes except the converter's output directory

**Testing**: `cargo test` with the CPU-safe features in CI; `#[ignore]` GPU tests run by `make test-gpu`; the existing `testkit` conformance suite runs against `LocalGenerator` in the GPU tests

**Target Platform**: Linux x86_64 with an NVIDIA GPU (≥ 24 GB, compute capability ≥ 8.0) for `local-cuda`; any platform for the CPU-safe features

**Project Type**: Library (additions to an existing crate)

**Performance Goals**: SC-001 (1024 × 6 steps ≤ 10 s, × 9 steps ≤ 13 s, < 21 GB total), SC-002 (ready < 20 s from bf16), SC-005 (4K < 4 min, 8K < 15 min, < 23 GB)

**Constraints**: `#![forbid(unsafe_code)]`; no network at run time; host memory for loading bounded by one tensor; no default features; tests deterministic and offline

**Scale/Scope**: One model (Z-Image-Turbo), one generation at a time per generator; ~2,500 new lines; the transformer's blocks are candle's own (R4)

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | Pass, with the 019 deviation | The port is untouched. `LocalGenerator` is one more adapter behind a feature of the same crate, as spec 019 established (its Complexity Tracking justified one crate). `Upscaler` is a separate type, not a port change; it takes any picture, whoever made it. |
| I. In-memory reference adapter | Pass | `MemGenerator` stays the test reference; the CPU-safe pieces (tiling, blending, schedule, validation, converter) are unit-tested without the model. |
| II. One-line adoption, docs | Pass | README and `lib.rs` gain a `local` wiring example; doctests compile under `local` (CPU) and are `no_run`. `llms.md` and `docs/guides/imagegen-local.md` are updated; `make llms` regenerated. |
| II. Builder-first | Pass | `LocalGenerator::builder(model_dir)` with defaults (`steps` 9, `max_size` 1280, `TextEncoderMode::PerRequest`, cache 32, device 0); `Upscaler` is built from a `LocalGenerator` so it shares its loaded models. |
| III. `forbid(unsafe_code)` | Pass | Safe streaming safetensors reader instead of mmap (R3). The `forward` mirror contains no `unsafe`. |
| III. Lints, `thiserror`, `#[non_exhaustive]` | Pass | No new error type; new failures map onto `GenerateError` variants (`Invalid`, `OutOfMemory`, `Busy`, `Unreachable`, `Cancelled`, `BadOutput`). Load failures use a new `LoadError` (`#[non_exhaustive]`, `thiserror`). |
| III. Minimal default features | Pass | All new features are off by default. |
| III. Runtime toggles are config | Pass | Steps, max size, text-encoder mode, refine strength are runtime settings. Cargo features only select hardware support. |
| IV. Deterministic tests | Pass | CPU-seeded noise (R7); tiling and blending are pure functions; the converter is tested on a tiny fixture. GPU tests are `#[ignore]`. |
| IV. `cargo test --workspace --all-features` offline | **Deviation** | `--all-features` would enable `local-cuda`, which needs the CUDA toolkit. See Complexity Tracking. |
| V. Tracing, health | Pass | Spans `imagegen.generate` (existing), `imagegen.local.load`, `imagegen.upscale`, events per step/tile at `debug`; `health` reports device and models without generating. No description text in any event. |

Post-design re-check (after Phase 1): unchanged; the contract in `contracts/rust-api.md` adds types only, and the Makefile change is the single recorded deviation.

## Project Structure

### Documentation (this feature)

```text
specs/022-imagegen-candle/
├── plan.md              # this file
├── research.md          # Phase 0
├── data-model.md        # Phase 1
├── quickstart.md        # Phase 1
├── upstream-candle.md   # the mask-skip write-up for the owner to send
├── contracts/
│   └── rust-api.md      # public API added to mbr-imagegen
├── checklists/
│   └── requirements.md
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-imagegen/
├── Cargo.toml                    # features: local, local-cuda, local-flash-attn, upscale
├── src/
│   ├── lib.rs                    # re-exports under #[cfg(feature = "local")]
│   ├── local/
│   │   ├── mod.rs                # LocalGenerator, builder, ImageGenerator impl
│   │   ├── settings.rs           # LocalSettings, TextEncoderMode, size validation
│   │   ├── weights.rs            # safe streaming safetensors reader, fingerprint
│   │   ├── convert.rs            # convert_to_bf16 (streaming, CPU)
│   │   ├── worker.rs             # owning thread, busy guard, jobs, cancellation
│   │   ├── tiles.rs              # tile layout, blend weights (pure)
│   │   ├── schedule.rs           # schedule slicing, strength → entry step (pure)
│   │   ├── pipeline.rs           # encode, denoise, tiled decode, PNG
│   │   ├── errors.rs             # candle error → GenerateError mapping, LoadError
│   │   └── zimage/
│   │       ├── mod.rs
│   │       ├── NOTICE            # candle licence notice
│   │       └── transformer.rs    # vendored, mask skip, TODO(upstream)
│   └── upscale.rs                # Upscaler, UpscaleRequest (feature "upscale")
├── examples/
│   └── convert_bf16.rs           # model dir → bf16 transformer copy
└── tests/
    ├── local_cpu.rs              # validation, tiles, schedule, converter fixture, error mapping
    ├── local_gpu.rs              # #[ignore]: conformance suite, timings, OOM, determinism
    └── fixtures/tiny.safetensors # a few small tensors for the reader/converter tests
Makefile                          # test/lint/doc split, test-gpu target
docs/guides/imagegen-local.md     # new guide
```

**Structure Decision**: Additions inside `crates/mbr-imagegen`, following spec 019's single-crate shape. Each new module is gated by `local` (or `upscale`); CUDA-only code paths are `#[cfg(feature = "local-cuda")]` and flash attention `#[cfg(feature = "local-flash-attn")]`.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|---|---|---|
| `make test`/`lint`/`doc` no longer use plain `--workspace --all-features`: they exclude `mbr-imagegen` and test it with an explicit CPU-safe feature list | `local-cuda`/`local-flash-attn` need the CUDA toolkit (absent in CI) and a ~45 min kernel build | Cargo cannot exclude one feature from `--all-features`. A separate out-of-workspace crate loses shared lints and versioning; feature unification on the consumer's candle would turn CUDA on for every user; a `--cfg` flag is invisible to `cargo` and to readers. |
| ~110-line mirror of candle's `ZImageTransformer2DModel::forward` (`src/local/zimage.rs`) | The fused-attention path is unreachable while candle passes an all-ones mask | A git dependency on a patched fork is banned by `deny.toml` and breaks tag pinning; waiting for upstream blocks the feature. Revised during implementation: the blocks (`ZImageTransformerBlock`, `FinalLayer`, embedders, `patchify`) are public, so only the top-level `forward` is mirrored, not the ~1,090-line file. Deleted when candle ships the fix. |
