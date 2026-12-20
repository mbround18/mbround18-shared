# Spike 025 ledger

*Complete as of 2026-12-20, with the owner's ratings of all 60 clips (section "Owner ratings"). The LTX 13B at 1216 × 704 was not run: spec 026 caps the 13B at the measured 768 × 512.*

## Setup

- **Machine:** RTX 3090 Ti (24 GB; the desktop uses about 1.7 GB), 32 GB RAM, CUDA 12.0 (driver 595.104.02), Rust 1.100.1. Date: 2026-12-19.
- **GPU windows:** coordinated with the ThunderForge session.
  - Wan chunk 1 (text-to-video, 768 × 512) ran from 16:32 to 16:58: about 303–306 s per clip.
  - Window 1 ran from 15:38 to 16:11. It made the stills, the LTX 2B and 13B clips, the shared-GPU check and the Wan text embeddings.
- **Common settings:** 121 frames at 24 fps (5.04 s), a fixed seed per shot (`shots.toml`), and image-to-video stills from Z-Image-Turbo bf16 at 1152 × 768 and 1280 × 704. Z-Image took 14–15 s per still at 1152 × 768 on first use, and about 8.4 s at 1280 × 704.

| Model | Files (official) | Size | SHA-256 (checked against the repository's LFS id) | Licence |
|---|---|---|---|---|
| LTX-Video 0.9.8 2B distilled (baseline) | `ltxv-2b-0.9.8-distilled.safetensors` (oxide-lab mirror, byte-identical to Lightricks, see 023 spike) | 6.34 GB | `76aa8c47…` | LTXV Open Weights License 0.X |
| LTX-Video 0.9.8 13B distilled | `Lightricks/LTX-Video` `ltxv-13b-0.9.8-distilled-fp8.safetensors` | 15.69 GB | `111a3d07baa17f520e98b571e7916139ae0865c9a24b7534529d6b9e74264db3` ✓ | LTXV Open Weights License 0.X |
| Wan 2.2 TI2V-5B | `Wan-AI/Wan2.2-TI2V-5B` (DiT in 3 shards, umT5-XXL bf16, VAE) | about 34 GB | every large file ✓ (`wan-lfs.sha256`) | Apache-2.0 |

**How each model ran:**
- **2B:** the shipped `mbr-videogen` path, in bf16 with flash attention.
- **13B:** the same port with a 13B preset. The official fp8 weights are held as bytes and converted per layer through a lookup table, because candle 0.11.1's fp8 cast on CUDA is broken (tasks T008). The decode is tiled (`12,2,4,3`).
  - The file's 480 fp8 tensors are exactly the 10 linear weights of each of the 48 blocks. It stores no scale tensors, and everything else is bf16.
- **Wan:** the official `Wan-Video/Wan2.2` code at `1ea34ff`, in a `uv` venv on Python 3.12, with torch 2.6.0+cu124 and the flash-attn 2.7.4.post1 wheel.
  - It uses the official defaults: 50 steps, guidance 5.0, shift 5.0, UniPC, and the official negative prompt.
  - The umT5 embeddings are computed once by the official encoder and fed back, and the DiT is loaded as bf16. Both are numerically the official `--convert_model_dtype --t5_cpu` path, and they keep RAM inside what is free.
  - 768 × 512 is not an official TI2V size. It is called through the library, bypassing the CLI's size check.

## Runs

| Shot | Mode | Size | Model | Form | Load (s) | Render (s) | Peak VRAM (MiB, incl. desktop) | Peak RSS (MiB) | Outcome |
|---|---|---|---|---|---|---|---|---|---|
| tavern | i2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 16.0 | 64.1 | 21457 | 7130 | ok |
| tavern | i2v | 768×512 | ltx-2b | bf16 | 9.7 | 28.8 | 16395 | 7260 | ok |
| tavern | t2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 17.0 | 61.8 | 21265 | 7150 | ok |
| tavern | t2v | 768×512 | ltx-2b | bf16 | 10.0 | 27.7 | 16395 | 7245 | ok |
| tavern | t2v | 768×512 | wan22-ti2v-5b | bf16, T5 embeddings precomputed, offload_model | 7.3 | 303.2 | 21928 | 12764 | ok |
| hands | i2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 16.0 | 63.0 | 21457 | 7130 | ok |
| hands | i2v | 768×512 | ltx-2b | bf16 | 9.7 | 27.8 | 16395 | 7131 | ok |
| hands | t2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 17.0 | 61.9 | 21265 | 7150 | ok |
| hands | t2v | 768×512 | ltx-2b | bf16 | 10.0 | 27.0 | 16395 | 7176 | ok |
| hands | t2v | 768×512 | wan22-ti2v-5b | bf16, T5 embeddings precomputed, offload_model | 7.3 | 304.1 | 21928 | 16034 | ok |
| eyes | i2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 16.0 | 62.9 | 21457 | 7130 | ok |
| eyes | i2v | 768×512 | ltx-2b | bf16 | 9.7 | 27.3 | 16395 | 7137 | ok |
| eyes | t2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 17.0 | 60.7 | 21265 | 7262 | ok |
| eyes | t2v | 768×512 | ltx-2b | bf16 | 10.0 | 26.5 | 16395 | 7146 | ok |
| eyes | t2v | 768×512 | wan22-ti2v-5b | bf16, T5 embeddings precomputed, offload_model | 7.3 | 304.5 | 19932 | 16516 | ok |
| occlusion | i2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 16.0 | 62.8 | 21476 | 7137 | ok |
| occlusion | i2v | 768×512 | ltx-2b | bf16 | 9.7 | 28.0 | 16395 | 7138 | ok |
| occlusion | t2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 17.0 | 61.1 | 21265 | 7260 | ok |
| occlusion | t2v | 768×512 | ltx-2b | bf16 | 10.0 | 27.1 | 16395 | 7242 | ok |
| occlusion | t2v | 768×512 | wan22-ti2v-5b | bf16, T5 embeddings precomputed, offload_model | 7.3 | 305.4 | 19676 | 16433 | ok |
| motion | i2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 16.0 | 61.5 | 21456 | 7137 | ok |
| motion | i2v | 768×512 | ltx-2b | bf16 | 9.7 | 27.8 | 16395 | 7138 | ok |
| motion | t2v | 768×512 | ltx-13b | fp8->bf16 per layer, decode tiles 12,2,4,3 | 17.0 | 61.0 | 21265 | 7266 | ok |
| motion | t2v | 768×512 | ltx-2b | bf16 | 10.0 | 26.9 | 16395 | 7172 | ok |
| motion | t2v | 768×512 | wan22-ti2v-5b | bf16, T5 embeddings precomputed, offload_model | 7.3 | 306.2 | 19078 | 16434 | ok |

## Sharing one card with the image model

| Candidate | Still (s) | Switch and clip (s) | Peak VRAM (MiB) | Result |
|---|---|---|---|---|
| LTX 13B | 23.8 (includes warm-up) | 73.3 | 21,624 | ok: 121 frames |
| LTX 2B | see 024 (`tests/shared_gpu.rs`) | | | ok |

## Notes before the blind rating

- **2026-12-19, owner's first look, not blind.** The owner was sent the labelled 2B and 13B hands clips (text-to-video and image-to-video) and said the 13B is "leagues better".
  - So the hands shot's 2B-versus-13B comparison is no longer blind. The blind rating still covers the other four shots and every comparison involving Wan.
- **Same day, later.** The owner then watched every clip in the run folders, labelled ("they all look great"). From here on the rating is not blind for any shot: it is recorded as a labelled rating, which the decision has to allow for.
- **Owner direction (2026-12-19):** keep both LTX models, the 2B for fast previews and the 13B for final renders, as a render pipeline.
  - Evidence already in hand: with the same seed and prompt, the 2B and the 13B frame a text-to-video shot differently (hands), so a 2B text-only draft previews the idea, not the shot.
  - Image-to-video from a shared still keeps composition across both.
  - Still to measure in chunk 3: whether a cheaper 13B run (smaller size, same seed) predicts its own full render.
- **Owner direction (2026-12-19), continued:** Wan 2.2 is "not bad at all", and being able to pick and choose between models is valuable.
  - So the recommendation should cover more than one adapter behind the existing `VideoGenerator` port: the LTX quality tiers first, because they cost little; a Wan adapter as its own, larger spec. Wan's Apache-2.0 licence counts in its favour.

## Chunk 4 (2026-12-19, spec 026): the tiers on the GPU, and what a cheap 13B run predicts

RTX 3090 Ti, flash attention, 768 × 512, 121 frames, models loaded, through the crate's own `LocalVideoGenerator` (not the spike harness). SSIM is each cheap clip against the 7-step final of the same request and seed (cheap clip scaled to 768 × 512 first); 1.0 is identical.

| Variant | Time per clip | SSIM, from a still (3 shots) | SSIM, from a description (3 shots) |
|---|---|---|---|
| final, 13B 7 steps | 51–63 s | — | — |
| preview tier, 13B 4 steps | 39–42 s | 0.79 / 0.86 / 0.88 | 0.66 / 0.70 / 0.80 |
| 13B 3 steps | 35 s | 0.78 / 0.85 / 0.85 | 0.63 / 0.66 / 0.79 |
| 13B 2 steps | 30–31 s | 0.76 / 0.81 / 0.80 | 0.61 / 0.64 / 0.76 |
| 13B 7 steps at 512 × 352 | 21–22 s | 0.59 / 0.67 / 0.68 | 0.40 / 0.48 / 0.49 |

- About 4 s per step and about 23 s fixed (decode in the 13B's small tiles, plus encode), so fewer steps can't get much below half the final's time.
- A still-anchored clip runs about 10 s longer than a description-only one at 7 steps (63 against 52 s).
- `final_tier_renders_in_time`: final 61.2 s (SC-001 passes, under 90 s); preview 39.6 s, 65 % of the final, so SC-007 (at most half) fails at 4 steps.
- `tiers_share_one_card` passes: draft 32.1 s, a Z-Image still 25.2 s, preview 51.3 s and final 51.5 s (each including the switch it needed), draft override 23.0 s; peak 21.8 GB with the desktop.

## Wan chunk 2 (2026-12-19): Wan 2.2 TI2V-5B from a still, 768 × 512

Same settings as chunk 1 (bf16 DiT, CPU offload, precomputed T5, 50 steps), 121 frames, each shot started from its 1152 × 768 still.

| Shot | Render | Peak VRAM (with 1.9 GB desktop) | Peak RAM |
|---|---|---|---|
| tavern | 318 s | 22.1 GB | 12.8 GB |
| hands | 304 s | 22.1 GB | 14.7 GB |
| eyes | 304 s | 19.7 GB | 14.8 GB |
| occlusion | 306 s | 19.6 GB | 14.8 GB |
| motion | 306 s | 19.6 GB | 14.8 GB |

Load 17 s. Image-to-video costs the same as from a description (303–306 s in chunk 1): about 5× the LTX 13B final (61–63 s from a still).

## Wan chunk 3 (2026-12-19): Wan 2.2 TI2V-5B at its native 1280 × 704

From the 1280 × 704 stills, 121 frames, same settings as chunks 1 and 2.

| Shot | Denoising (50 steps) | Outcome | Peak VRAM (with 1.9 GB desktop) | Peak RAM |
|---|---|---|---|---|
| hands | 13 min 34 s (16.3 s per step) | out of memory in the VAE decode, after 823 s | 23.9 GB | 12.8 GB |
| eyes | 13 min 44 s (16.5 s per step) | out of memory in the VAE decode, after 837 s | 23.9 GB | 15.2 GB |

- Denoising fits; the official code then decodes the whole clip at once, which does not fit beside a desktop on a 24 GB card. A tiled decode, as the LTX port already does, would be needed; the clips themselves were not made.
- Even with that fixed, a native-size clip costs about 14 minutes of denoising: about 2.7× Wan at 768 × 512 and about 13× the LTX 13B final.

## Owner ratings (2026-12-20)

The owner rated all 60 clips in a local gallery: 1–5 for overall, for the shot's own test (hands, eyes and lids, object permanence, motion, scene life), and for following the prompt. 16 ratings were given blind (names, timings and order hidden), 44 labelled, after the owner had already watched every clip labelled; so these are an informed owner's judgement, not a blind test. No "best in group" picks were made.

**Models, 768 × 512 (10 clips each: 5 shots, from a still and from a description):**

| Model | Overall | Shot's own test | Follows prompt | Overall, from a still | Overall, from a description |
|---|---|---|---|---|---|
| LTX 2B | 3.4 | 3.2 | 3.5 | 3.2 | 3.6 |
| LTX 13B | 4.2 | 4.4 | 4.2 | 5.0 | 3.4 |
| Wan 2.2 5B | 3.6 | 3.6 | 4.0 | 3.2 | 4.0 |

- **SC-004** (a candidate beats the 2B by at least 1 point on hands, eyes and object permanence): the 13B averages 5.0 on those shots' own test against the 2B's 3.3 (+1.7); Wan averages 3.7 (+0.3).
- The 13B from a still scored 5 overall on every shot. From a description alone it drops to 3.4, below Wan's 4.0: Wan is the strongest model without a picture.
- Per shot (overall / own test / prompt):

| Shot | Mode | LTX 2B | LTX 13B | Wan 2.2 |
|---|---|---|---|---|
| tavern | still | 5 / 3 / 3 | 5 / 3 / 3 | 3 / 3 / 3 |
| tavern | description | 4 / 4 / 3 | 3 / 3 / 3 | 5 / 5 / 5 |
| hands | still | 3 / 4 / 3 | 5 / 5 / 5 | 5 / 5 / 5 |
| hands | description | 3 / 4 / 5 | 3 / 5 / 3 | 5 / 3 / 5 |
| eyes | still | 4 / 3 / 3 | 5 / 5 / 5 | 3 / 3 / 3 |
| eyes | description | 4 / 3 / 3 | 3 / 5 / 5 | 5 / 5 / 5 |
| occlusion | still | 1 / 1 / 1 | 5 / 5 / 5 | 3 / 3 / 5 |
| occlusion | description | 5 / 5 / 5 | 5 / 5 / 5 | 2 / 3 / 3 |
| motion | still | 3 / 3 / 4 | 5 / 5 / 5 | 2 / 3 / 3 |
| motion | description | 2 / 2 / 5 | 3 / 3 / 3 | 3 / 3 / 3 |

**Preview study (13B, tavern, hands and eyes, from a still and from a description; 6 clips each):**

| Variant | Time | Overall | Overall, from a still | Overall, from a description |
|---|---|---|---|---|
| final, 7 steps | 51–63 s | 3.7 | 4.0 | 3.3 |
| preview tier, 4 steps | 39–42 s | 3.5 | 3.7 | 3.3 |
| 3 steps | 35 s | 3.2 | 4.0 | 2.3 |
| 2 steps | 30–31 s | 1.2 | 1.3 | 1.0 |
| 7 steps at 512 × 352 | 21–22 s | 3.0 | 3.3 | 2.7 |

- The 4-step preview rates within 0.2 of its final; 2 steps collapses (1.2). This backs spec 026's choice of 4 steps over 2.

**Owner's notes, by theme:**
- **Eyes:** both LTX models flutter or lose focus ("eyes can't seem to focus", 2B; "flutters eyes weird, a bit over-exposed but good", 13B); Wan's tavern eyes "come off as drunk and phase through eyelids".
- **Hands and cards:** the 13B's hands are good but "cards never move" from a description; from a still it "handles their movement well". On Wan and the 2B, faster motion hides the artefacts ("the faster pace of this one hides the jank").
- **Motion:** the 2B's knight swaps sword and cape; Wan's sword is "rubber" and its motion "chokes".
- **Style:** the 13B's tavern from a description is "very cartoon"; so are Wan's hands from a description.
