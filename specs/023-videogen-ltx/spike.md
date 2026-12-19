# Spike: LTX-Video 0.9.8 2B distilled on candle (2026-12-18)

Settles SC-001's estimate before planning. Prompt→video only: `candle-video` has no image conditioning, so SC-002 stays unmeasured.

## Setup

- RTX 3090 Ti (24 GB, ~3 GB used by the desktop), 32 GB RAM, CUDA 12.0, Rust 1.100.1.
- `candle-video` (FerrisMind) at `c2d209b`, built `--release --features cuda,flash-attn` against its candle fork (`addb4aa`). The build took 46 min, because the flash kernels recompiled.
- Weights: `oxide-lab/LTX-Video-0.9.8-2B-distilled`.
  - `ltxv-2b-0.9.8-distilled.safetensors` is byte-identical to Lightricks' official file (SHA-256 `76aa8c47…`).
  - The T5-XXL encoder is `Q5_K_M` GGUF, byte-identical to `city96/t5-v1_1-xxl-encoder-gguf` (`b51cbb10…`, Apache-2.0). It runs on the CPU.
- Preset: 7 distilled steps, bf16, seed 7, GIF output, offline.

## Results

| Clip | Generate (denoise + VAE decode) | Total run | Peak VRAM (incl. desktop) | Peak RSS |
|---|---|---|---|---|
| 97 f, 768 × 512 (cold) | 11.6 s | 55.9 s | 15.8 GB | 6.5 GB |
| 97 f, 768 × 512 (second run) | 11.6 s | 54.8 s | 15.8 GB | 6.5 GB |
| 49 f, 768 × 512 | 6.1 s | 49.3 s | 13.2 GB | 6.5 GB |
| 97 f, 512 × 320 | 5.0 s | 47.6 s | 12.3 GB | 6.5 GB |
| 97 f, 1216 × 704 | 25.5 s | 69.7 s | 21.0 GB | 6.5 GB |

Where the 55 s goes, for 97 frames at 768 × 512 (each run is a fresh process):

| Stage | Time |
|---|---|
| T5 load + encode on CPU (GGUF Q5_K_M) | 36.5 s |
| Model load (DiT + VAE, 6.3 GB) | 5.7 s |
| Denoise, 7 steps | 5.2 s |
| VAE decode | 5.4 s |
| GIF write | 0.7 s |

## Findings

- **SC-001 holds with a wide margin.** With models loaded, a 97-frame 768 × 512 clip takes 11.6 s, against the < 60 s target, and uses 15.8 GB, against < 20 GB. Tighten SC-001 to < 20 s and < 18 GB.
- **The text encoder is the bottleneck**: it accounts for two thirds of a cold run. In a long-lived generator, keep T5 loaded on the CPU and cache encodings by description, as 022 does for Qwen. Running T5 on the GPU needs another 3.3 GB (Q5) or about 9.5 GB (bf16). That is affordable at 768 × 512, but not at 720p.
- **720p (1216 × 704, 97 f) fits** at 21.0 GB with the desktop's share, and takes 25.5 s. That is the practical ceiling on 24 GB: it leaves no room for `mbr-imagegen`'s models in the same process.
- **Sharing the GPU with imagegen (US4)**: Z-Image's 12 GB transformer plus LTX's 6.3 GB, plus working memory, exceed 21 GB at 768 × 512 video. So the two cannot both stay resident. The plan needs one model set loaded at a time, or a size limit.
- **Quality, by eye**: the scene, lighting and camera stay coherent across all 97 frames. Subjects are soft at 768 × 512; at 720p the subject is sharper but has weak limb motion. That is acceptable for TTRPG scene and ambience clips, not for close character animation.
- **Dependency**: `candle-video` still pins a git fork of candle (banned by `deny.toml`), and it has `unsafe` in its sources. The plan's choice (port the LTX pieces onto crates.io candle, or upstream them) stands.
