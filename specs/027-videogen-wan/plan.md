# Implementation Plan: Wan 2.2 adapter

**Branch**: `027-videogen-wan` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/027-videogen-wan/spec.md`, spike 025's ledger and recommendation, and the official files the spike downloaded.

## Summary

`mbr-videogen` gains `WanVideoGenerator` behind the `wan` feature: a port of Wan 2.2 TI2V-5B (umT5-XXL, the Wan DiT, the Wan 2.2 VAE, UniPC) on candle.
- **Shared machinery:** the worker becomes generic over a crate-private `Pipeline` trait, so Wan reuses the job queue, `GpuLock`, cancel, release and out-of-memory recovery. Frame rules become per family (`4k + 1` for Wan).
- **Memory:** the DiT runs in bf16 from the official F32 file; umT5 runs on the card only when a prompt isn't cached; the VAE decodes in tiles, which is what native size needs.
- **Files:** the official repo's `.pth` files are read with candle's restricted pickle reader (no code runs), after their hashes are checked.
- **Correctness:** checked against the official code's tensors, as the LTX port was.

## Technical Context

**Language/Version**: Rust 2024, latest stable (1.100).

**Primary Dependencies**: the existing ones: candle 0.11.1 (`cuda`, flash attention under `local-flash-attn`), `tokenizers` 0.23 (the umT5 tokenizer JSON), `mbr-imagegen` (weights loader, `GpuLock`), `half`, `sha2`. Nothing new.

**Storage**: model files on disk (about 34 GB), in a directory the caller names.

**Testing**: `cargo nextest`; CPU tests and the testkit suite in CI; parity and clip tests `#[ignore]`, run in agreed GPU windows.

**Target Platform**: Linux with CUDA (measured on an RTX 3090 Ti, 24 GB). CPU builds compile and run the CPU tests.

**Project Type**: Library crate (`mbr-videogen`).

**Performance Goals**: 5 s at 768 × 512 under 6 minutes (spike: 303–318 s with the official code); peak RAM under 20 GB.

**Constraints**: 24 GB card with about 1.7 GB of desktop; 32 GB RAM; official files only; no `unsafe`.

**Scale/Scope**: about 3,000–4,000 lines (spike estimate), plus the worker refactor (about 300).

## Constitution Check

| Principle | Check |
|---|---|
| I. Agnostic core + adapters | **Pass.** The core port and types don't change. Wan is a second adapter under `local`, chosen by the caller. |
| II. One line, one file | **Pass.** `WanVideoGenerator::builder(dir).finish()` works with defaults. The guide gains a Wan section; README and `llms.md` get the wiring example. |
| III. Strictly linted | **Pass.** No `unsafe` (the pickle reader is safe Rust); error enums stay non-exhaustive; `wan` is off by default. |
| IV. Test-first, deterministic | **Pass.** File verification, frame rules, the scheduler's schedule, RoPE tables and the worker refactor get CPU tests first; seeded noise as in LTX. Parity tests are ignored GPU tests against dumped references. |
| V. Observability | **Pass.** `videogen.generate` names the model; new spans for text encoding (cached or not), denoising and tiled decoding. |

There are no violations.

## Project Structure

### Documentation (this feature)

```text
specs/027-videogen-wan/
├── spec.md
├── plan.md              this file
├── research.md          decisions R1–R10 and the files' facts
├── data-model.md
├── contracts/api.md
├── quickstart.md
├── checklists/requirements.md
└── tasks.md             /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-videogen/
├── Cargo.toml                   feature `wan`
├── src/local/
│   ├── worker.rs                generic over Pipeline; WanVideoGenerator shares it
│   ├── pipeline.rs              LTX's Pipeline impl
│   ├── settings.rs              FamilySettings: frame step, limits per family
│   └── wan/                     NEW (wan)
│       ├── mod.rs               WanVideoGenerator, builder, describe
│       ├── config.rs            WanConfig consts
│       ├── files.rs             expected files, hashes, .pth and safetensors loading
│       ├── umt5.rs              umT5-XXL encoder (relative position bias per layer)
│       ├── transformer.rs       Wan DiT, 3D RoPE, modulation, CFG batch
│       ├── vae.rs               Wan 2.2 VAE, causal 3D convs, tiled decode
│       ├── scheduler.rs         UniPC flow-matching, shift 5
│       └── pipeline.rs          Wan's Pipeline impl (phases, cache, i2v mask)
└── tests/
    ├── wan_cpu.rs               files, frames, limits, testkit
    └── wan_gpu.rs               ignored: parity, clips, shared card, native size
docs/guides/videogen-local.md    a Wan section
crates/mbr-videogen/README.md, llms.md, CHANGELOG.md
```

**Structure decision**: Wan lives in `mbr-videogen` under `local/wan/`, behind its own feature, and shares the worker through a crate-private trait.

## Complexity Tracking

There are no violations to justify.
