# Quickstart: validating spec 022

## Prerequisites

- **CI / any machine**: the pinned Rust toolchain. No GPU.
- **GPU validation**: Linux, NVIDIA GPU ≥ 24 GB (reference: RTX 3090 Ti), CUDA toolkit, `CUDA_COMPUTE_CAP` set (e.g. `86`), about 50 GB free disk, and the Z-Image-Turbo files from `Tongyi-MAI/Z-Image-Turbo` (Apache-2.0) in a local directory. The crate never downloads; the guide says how to fetch them.

## 1. CPU checks (what CI runs)

```bash
make lint test doc
```

Expected: `mbr-imagegen` builds with `comfyui,mem,testkit,local,upscale`; `tests/local_cpu.rs` passes (size validation, tile layout and weights for sizes 512–8192, schedule slicing, strength mapping, error mapping, reader and converter on `tests/fixtures/tiny.safetensors`); GPU tests are listed as ignored. Running it 10 times gives the same result (SC-007).

## 2. Convert the transformer to bf16 (once)

```bash
cargo run -p mbr-imagegen --example convert_bf16 --features local --release -- <model-dir> <bf16-dir>
```

Expected: about 11.5 GB written; process RSS stays under 1 GB.

## 3. GPU tests (by hand)

```bash
MBR_IMAGEGEN_MODEL_DIR=<bf16-dir> CANDLE_FLASH_ATTN_BUILD_DIR=<cache-dir> make test-gpu
```

Runs `tests/local_gpu.rs`:

| Check | Pass when | Spec |
|---|---|---|
| Conformance suite | all pass | SC-003 |
| 1024 × 6 steps / × 9 steps | ≤ 10 s / ≤ 13 s, peak total GPU memory < 21 GB | SC-001 |
| Cold start from bf16 | ready < 20 s | SC-002 |
| Same seed twice | identical bytes | FR-010 |
| 50 mixed requests | no failure; held memory ≤ first largest request | SC-004 |
| Cancel mid-run, 10 trials | returns within one step | SC-006 |
| Forced OOM, then 768 | `out_of_memory`, then success | Story 2 |
| Upscale 1024 → 4096 / → 8192 | < 4 min / < 15 min, < 23 GB | SC-005 |

## 4. Look at the pictures

The GPU tests write their outputs to `target/imagegen-gpu/`. Inspect crops across tile boundaries of the 4K and 8K outputs for seams, and the subject for duplicated features (SC-005).
