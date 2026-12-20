# Implementation Plan: LTX quality tiers

**Branch**: `026-ltx-quality-tiers` | **Date**: 2026-12-19 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/026-ltx-quality-tiers/spec.md`, plus spike 025's ledger and the spike code on branch `025-spike-code`, which is never merged.

## Summary

The local LTX adapter gains three tiers:
- **draft:** the 2B;
- **preview:** the 13B with fewer steps (count settled by spike 025's chunk 3);
- **final:** the 13B at full settings.

How it fits together:
- **Core types:** the tier is a core type. A request can carry one, and a clip and a generator description report it. Nothing in the core names a model.
- **Local adapter:** the adapter keeps one worker and one card. A request for a tier whose model isn't loaded releases the loaded transformer and VAE, then loads the other model.
  - That switch happens inside the job, so inside the GPU lock. The 2B and the 13B are never resident together.
  - The T5 text encoder stays loaded, because both models share it.
- **13B weights:** the 13B is the spike's code made proper:
  - its preset becomes a `const` preset;
  - fp8 weights are kept as raw bytes by the shared loader and turned into bf16 per layer through a 256-entry table (exact, no fp8 kernels);
  - decode tiles are set per model.

## Technical Context

**Language/Version**: Rust 2024, latest stable (1.100).

**Primary Dependencies**: the existing ones. That's candle 0.11.1 (with `cuda` and flash-attention under `local`), `mbr-imagegen` (its weight loader and `GpuLock`), `thiserror` and `tokio`. Nothing new.

**Storage**: Model files on disk, as today. The 13B file sits in the same model directory as the 2B's, beside the shared text encoder.

**Testing**: `cargo nextest`; the shared `testkit` suite, CPU-only and run for every tier; ignored GPU tests in `tests/shared_gpu.rs`.

**Target Platform**: Linux with CUDA (sm 8.0 or newer for the measured path). CPU-only builds compile everything except `local`.

**Project Type**: Library crates (`mbr-videogen`; a small change to `mbr-imagegen`'s weight loader).

**Performance Goals**: from the spec, at 768 × 512 with 121 frames:
- final under 90 s (61 s measured);
- draft under 40 s (27 s measured);
- preview at most half the final's time.

**Constraints**:
- A 24 GB card with about 1.7 GB used by the desktop.
- Peak RAM about 7.2 GB per model.
- Switching model costs one reload: 10 s for the 2B, 17 s for the 13B.

**Scale/Scope**: about 600 to 900 lines of code and tests, plus docs.

## Constitution Check

| Principle | Check |
|---|---|
| I. Agnostic core + adapters | **Pass.** `VideoTier` and its fields in the request, the clip and the description are core and model-free. Only `local` maps tiers to LTX models. `mem` honours tiers with no model behind them. |
| II. One line, one file | **Pass.** No new feature flag: tiers come with `local` and the core. The README, `llms.md` and the guide each get a tiers section. |
| III. Strictly linted | **Pass.** `VideoTier` is `#[non_exhaustive]` and the error variants stay non-exhaustive, under the same lint set. There is no `unsafe`: the fp8 table is a safe `index_select`. |
| IV. Test-first, deterministic | **Pass.** These get CPU tests before the code: the fp8 byte decode (all 256 values, against the format's definition), tier resolution, the per-tier files and errors, and the testkit's tier checks. GPU checks stay `#[ignore]`. |
| V. Observability | **Pass.** The `videogen.generate` span records `tier` and `model`. The load span records the model and why it loaded (first load, reload after release, or tier switch). |

There are no violations.

**Public type changes:**
- `VideoRequest`, `GeneratedClip` and `VideoGeneratorInfo` each gain one field, so callers that build them with struct literals must add it. Those structs aren't `#[non_exhaustive]`, and the crate is pre-1.0 (0.3.x).
- The CHANGELOG records this under "Changed". It's the only breaking change.

## Project Structure

### Documentation (this feature)

```text
specs/026-ltx-quality-tiers/
├── spec.md
├── plan.md              this file
├── research.md          decisions R1–R8
├── data-model.md        VideoTier, the variants, provenance
├── contracts/api.md     the public API changes
├── quickstart.md        how to validate
├── checklists/requirements.md
└── tasks.md             /speckit-tasks
```

Spike 025's ledger and recommendation move onto this branch (owner decision), under `specs/025-video-model-spike/`.

### Source Code (repository root)

```text
crates/mbr-videogen/
├── src/types.rs            VideoTier; VideoRequest.tier + with_tier; GeneratedClip.tier/model; VideoGeneratorInfo.tier
├── src/mem.rs              tier-aware MemVideoGenerator (default tier, per-tier max_frames, provenance)
├── src/testkit.rs          tier checks in run_happy_path when the generator reports a tier
├── src/compose.rs          Scene::tier passes the tier to every clip request
├── src/local/
│   ├── variant.rs          NEW: Variant {Ltx2b, Ltx13b}: file, preset, licence, model name, tiling, limits; tier → (variant, steps)
│   ├── worker.rs           builder .tier(); worker switches variant per job; describe() per default tier
│   ├── pipeline.rs         Models keeps T5 and holds one variant's device models; per-variant tiling
│   ├── settings.rs         per-tier steps and limits
│   └── ltx/
│       ├── config.rs       ltxv_098_13b_distilled()
│       ├── weights.rs      ModelFiles per variant; fp8 tensor names from the header
│       └── transformer.rs  Linear with optional fp8 table (no global state)
└── tests/
    ├── tiers.rs            NEW: CPU tests (resolution, mem provenance, testkit over every tier, errors)
    └── shared_gpu.rs       + the draft/preview/final/override sequence (ignored)

crates/mbr-imagegen/src/local/weights.rs   F8_E4M3 recognised; load_tensors_raw_fp8 keeps it as u8 bytes
docs/guides/videogen-local.md               a section on tiers
crates/mbr-videogen/README.md, llms.md, CHANGELOG.md
```

**Structure decision**: Everything stays in `mbr-videogen`, apart from one loader option in `mbr-imagegen`. No new crate and no new feature flag.

## Complexity Tracking

There are no violations to justify.
