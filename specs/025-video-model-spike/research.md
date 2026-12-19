# Research: spike 025

Phase 0. Facts were checked on 2026-12-19 against the official repositories' file listings, the local reference port (`~/development/spikes/candle-video` at `c2d209b`), and this crate.

## R1. The 13B runs on our LTX port with a new preset

- **Decision**: Run LTX-Video 0.9.8 13B distilled through `mbr-videogen`'s own LTX port, adding a 13B `Preset`. Do not use a separate runner.
- **Rationale**:
  - The reference port's 13B distilled preset differs from the 2B only in values our `Preset` already holds:
    - the transformer has `num_layers` 48 (2B: 28), `attention_head_dim` 128 (2B: 64), and `cross_attention_dim` 4096 (2B: 2048), with `caption_channels` the same at 4096;
    - the VAE and scheduler configs are the same;
    - inference uses the same 7 distilled timesteps (`1.0 … 0.725`), the same `decode_timestep` 0.05 and `decode_noise_scale` 0.025, and `skip_block_list` `[42]`.
  - The T5-XXL encoder, its encoding cache, the VAE, the scheduler, the MP4 encoder, looping and `Scene` are all reused, so the 13B is measured exactly as it would ship.
- **Check before trusting it**: the official file's tensor names and shapes must match what the preset expects. The spike's first step lists them and compares.
- **Alternatives**:
  - ComfyUI: rejected. It adds a second runtime and measures something we would not ship.
  - The reference port: kept as the cross-check if our port's 13B output looks wrong.

## R2. Which form of the 13B fits 24 GB

| Form | Size | Source | Fits? |
|---|---|---|---|
| bf16 `ltxv-13b-0.9.8-distilled.safetensors` | 28.58 GB | official | no |
| fp8 `ltxv-13b-0.9.8-distilled-fp8.safetensors` | 15.69 GB | official | likely, see below |
| GGUF Q8_0 / Q6_K / Q5_K_M (`biali/ltxv-gguf`) | 14.0 / 10.9 / 9.8 GB | third-party | yes, but see below |

- **Decision**: try these in order, and keep the first that runs and fits:
  1. **The official fp8 file.** The weights stay fp8 on the GPU (15.7 GB), and each layer's linear weights are converted to bf16 just before use and dropped after. The 3090 has no fp8 compute, so this is a conversion step, not fp8 maths.
  2. **A local Q8_0 quantisation of the official bf16 file**, made on this machine with candle's own quantiser. That keeps provenance official: we quantise, nobody else does.
  3. **Blocks moved between the CPU and the GPU**, from the official file.
- **The third-party GGUFs are not used.** They are conversions, so they cannot be byte-verified against an official file (spec FR-009). If routes 1–3 all fail, the ledger says so, and a GGUF run is offered to the owner as an explicitly unverified extra.
- **Memory estimate for route 1** (768 × 512 × 121 frames = 4992 × 1.25 latent tokens):
  - The transformer's activations are small, tens of MB per tensor.
  - The 2B's peak (16.9 GB with the desktop's 3 GB) was dominated by the VAE decode, not the transformer.
  - So the 13B route 1 needs about 15.7 GB of weights, the VAE's 1–2 GB, and the decode's working memory.
  - That is over 24 GB, **unless the transformer is released before the decode**. The spike pipeline drops it before decoding, as `release()` already does for device models.
- **Spec change**: the spec's assumption put "a byte-verified quantised copy" first. No such copy exists, so the assumption is updated to the order above.

## R3. Wan 2.2 runs with its reference code in a throwaway environment

- **Decision**:
  - Use the official `Wan-Video/Wan2.2` code at a pinned commit, in a `uv` virtualenv on Python 3.12, under `~/development/spikes/wan22/`.
  - Get the weights from `Wan-AI/Wan2.2-TI2V-5B`, at about 34 GB:
    - the 20 GB DiT in 3 shards;
    - the 11.4 GB umT5-XXL encoder in bf16;
    - the 2.8 GB VAE.
- **Rationale**:
  - There is no Rust port. The reference code is what any port would be judged against.
  - The system Python (3.15) is too new for current PyTorch wheels, and `uv` is installed.
  - Docker with GPU passthrough would also work, but adds a 10+ GB image for no measurement benefit.
- **Settings**:
  - `--task ti2v-5B --size 1280*704`, with `--offload_model True --convert_model_dtype --t5_cpu`, as the official instructions give for 24 GB.
  - 121 frames at 24 fps, the model's default (5.04 s).
  - The official default number of sampling steps (50), recorded as a setting.
- **Risk**: 768 × 512 is not an official TI2V size. If it errors or degrades, the ledger records that, and Wan is compared at its native 1280 × 704 against LTX at both sizes.
- **Wan 2.2 A14B** (two 14B experts, about 28 GB each in bf16) is out unless the TI2V-5B wins on quality (spec). It is not downloaded up front.
- **Alternative**: ComfyUI's native Wan nodes. Rejected for the same reason as in R1: measure the reference, not a third implementation.

## R4. Same length, same frames, same stills

- Both families make `4k + 1` / `8k + 1` frame counts, and **121 frames at 24 fps** (5.04 s) is valid for both. Every clip uses it.
- The image→video stills are made once with the shipped Z-Image path at the clip's aspect ratio (1152 × 768, or 1280 × 704 for native-size runs), with one seed per shot. All three models get the same PNG.
- LTX conditions on the still as its first frame. Wan TI2V takes it as the starting image. The ledger records each model's mode.

## R5. Blind rating

- **Decision**: build one comparison video per shot × mode × size: the three clips tiled side by side under the labels A, B and C.
  - The label order is shuffled per comparison with a seeded permutation.
  - The key is written to `key.json` outside the repository and is not shown until the ratings are in.
  - Tiling uses `ffmpeg` (`hstack`, plus a label drawn on each tile), which is installed.
- **Ratings**: one form per comparison (the `agent-confirm` page, or a table in chat if the owner prefers), giving 1–5 for hands, eyes and blinks, object permanence, motion, and prompt adherence per label.
  - About 20 comparisons at about 1 minute each is under 30 minutes (SC-002).
- The comparison videos are sent to the owner with `SendUserFile`. They play on a phone.

## R6. Measurement

- **Time**: wall-clock time from request to MP4 bytes, with the models already loaded (a warm-up clip is discarded). The load time is recorded separately.
- **GPU memory**: an `nvidia-smi` sampler every 200 ms, as in 023 and 024. The desktop's baseline is recorded and subtracted in a second column.
- **RAM**: the process's peak RSS, from `/proc/<pid>/status` `VmHWM`. For Wan, read the Python process.
- **Sharing the card with the image model**: for each LTX form, run Z-Image then the candidate under one `GpuLock::new(Residency::Exclusive)`, and record whether both complete and how long the switch takes. Wan is a separate process, so it is checked by running a Z-Image still and then Wan back to back. Sharing it in-process would need a port, so the ledger notes that.

## R7. GPU time budget and windows

The estimates below are not measurements:

| Model | Per 121-frame clip at 768 × 512 | At native size | Clips | GPU time |
|---|---|---|---|---|
| 2B | about 20 s | n/a (same) | 10 | about 5 min |
| 13B, route 1 | about 1–2 min | n/a (same) | 10 | about 20 min |
| Wan TI2V-5B | about 3–4 min | about 9 min | 20 | about 2–2.5 h |

- Run it in at least three windows coordinated with ThunderForge: LTX 2B + 13B; Wan at 768 × 512; Wan native.
- Downloads (about 64 GB) and environment setup use no GPU and run first.

## R8. Where the spike code lives

- **Decision**: put the spike harness (the 13B preset, the fp8 per-layer conversion, the runner example) on a separate branch, `025-spike-code`, worked in a git worktree.
  - It is **never merged**.
  - When the spike ends, its diff is saved as a patch under `~/development/spikes/` and the branch and worktree are deleted.
  - The `025-video-model-spike` branch carries only the spec, the plan, the ledger and the recommendation.
- **Rationale**: the spec's FR-010, and "nothing ships". If the 13B wins, the next spec implements it properly, test-first, and can start from the patch.
