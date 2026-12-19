# GPU test ledger

## 2026-12-18: first `make test-gpu` run (T018, T021, T025)

- RTX 3090 Ti (24 GB, ~3 GB used by the desktop), 32 GB RAM, CUDA 12.0, Rust 1.100.1.
- Built with `local-flash-attn` against candle 0.11.1 from crates.io. The cold build took 47 min, most of it flash kernels.
- Model dir: bf16 transformer converted with `convert_bf16`. `TextEncoderMode::PerRequest`.
- Result: **7 passed, 0 failed**, in 304 s.

| Test | Measured | Target |
|---|---|---|
| `conformance` (testkit suite on the real GPU) | pass | — |
| `timings_at_1024_and_peak_memory` | 1024², 9 steps: **10.5 s**; peak **18.1 GB** incl. desktop | < 13 s (SC-001), < 21 GB |
| `same_seed_same_bytes_and_non_square_sizes` | same seed → same bytes; 768 × 1280 in 9.4 s; 512² in 2.6 s | — |
| `a_second_job_is_busy_and_cancel_frees_the_worker` | `Busy`, then cancel frees the worker; cold build 10.2 s | — |
| `out_of_memory_is_reported_and_recovered_from` | 8192² → `OutOfMemory`; next 512² request succeeds | — |
| `upscale_to_4k` | 1024 → 4096 in **180 s**; peak **22.9 GB** | < 240 s |
| `upscale_to_8k` | skipped (`MBR_IMAGEGEN_GPU_LONG` not set) | < 15 min |

Review of `up-4096.png` (T025): no visible tile seams and no duplicated subject at the default refine strength. Fur and grass gain detail over the Lanczos base.

The timings match the spike: 10.5 s here against 10.9 s for 1024² at 9 steps. The guide's table stands.

Still to run: the 8K upscale with `MBR_IMAGEGEN_GPU_LONG=1`.
