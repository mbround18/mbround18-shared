# Data model: mbr-videogen (spec 023)

Types and rules. The public signatures are in `contracts/rust-api.md`.

## VideoRequest

| Field | Type | Rule |
|---|---|---|
| `prompt` | `String` | The description. Never logged, and never in an error or `Debug` (SC-007). |
| `negative_prompt` | `String` | Empty for none. Same privacy as `prompt`. |
| `image` | `Option<Bytes>` | PNG or JPEG for image→video; `None` for prompt→video. `Debug` shows its length only. |
| `width`, `height` | `u32` | Multiples of 32 (local adapter); each side ≥ 256; `width × height ≤ max_pixels` (default 768 × 512 = 393 216, which allows 768 × 512, 512 × 768 and 512 × 512). |
| `frames` | `u32` | `8n + 1`, from 9 to `max_frames` (default 97). |
| `fps` | `u32` | 1–60. The model runs at its native 24; the clip is re-timed to `fps`. |
| `seed` | `Option<u64>` | `None` means the generator picks one and reports it. |
| `run_label` | `String` | Free text for the consumer's tracing. |
| `max_bytes` | `u64` | Greater than zero. Exceeding it is `BadOutput`, with no bytes returned. |

Port-level `validate()` checks only what every adapter shares: sizes and frames above zero, `fps` in 1–60, and `max_bytes` above zero. Adapter rules (multiples of 32, `8n + 1`, the maxima) run in the adapter, before any GPU work. The `8n + 1` rule stays out of the port (spec assumption: no LTX specifics in the port).

## GeneratedClip

| Field | Type | Meaning |
|---|---|---|
| `bytes` | `Bytes` | The encoded clip. |
| `content_type` | `&'static str` | `video/mp4` for the local adapter. The mem adapter returns the same type, so consumers see one shape. |
| `frames` | `u32` | Frames in the clip. |
| `fps` | `u32` | Effective frame rate, as written in the container. |
| `width`, `height` | `u32` | The size used. It can differ from the request only for an image→video input that was cropped (US1-2); the request's size wins. |
| `seed` | `u64` | The seed used. |
| `raw_frames` | `Option<Vec<Bytes>>` | RGB8 frames (`width × height × 3` each), only when the request asked with `with_raw_frames()`. Off by default, because a 97-frame clip is 114 MB raw. |

## VideoGeneratorInfo

`adapter` (`"mem"`, `"local-ltx"`), `model` (`"ltx-video-0.9.8-2b-distilled"`), `licence` (`"LTXV Open Weights License 0.X"`, or empty for mem), and `fingerprint` (`sha256:…` over the weight files' names, sizes and headers, as in 022).

## VideoError

`#[non_exhaustive]`, `thiserror`. Its codes are identical to `mbr_imagegen::GenerateError::code()`:

| Variant | Code | When |
|---|---|---|
| `Unreachable` | `generator_unreachable` | The device was lost, or the worker thread is gone. |
| `Busy` | `other` | The GPU lock is held, or the generator is running a clip. |
| `OutOfMemory` | `out_of_memory` | Device allocation failed. The generator stays usable. |
| `Timeout` | `timeout` | Reserved for adapters with a deadline. |
| `Cancelled` | `cancelled` | The token was cancelled. |
| `BadOutput(String)` | `bad_output` | Over `max_bytes`; the input picture is not a picture; the encoder failed. |
| `Protocol(String)` | `other` | An unexpected internal failure (first line only, paths stripped). |
| `Invalid(&'static str)` | `other` | Size, fps, `max_bytes`, or input picture too small. |
| `InvalidFrames { requested, below, above }` | `other` | Not `8n + 1` or out of range. The message names the nearest valid counts, e.g. "frame count 100 is not valid; use 97 or 105". |

## Local generator settings (`LocalVideoGeneratorBuilder`)

| Setting | Default | Notes |
|---|---|---|
| `model_dir` | required | It must hold `ltxv-2b-0.9.8-distilled.safetensors`, `text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf` and `text_encoder_gguf/tokenizer.json`. |
| `steps` | 7 | The distilled preset's timesteps (1000, 979, 959, 938, 918, 703, 99 in model time). Other counts use the scheduler's spacing. |
| `max_pixels` | 393 216 | 768 × 512. |
| `max_frames` | 97 | Must itself be `8n + 1`. |
| `encoding_cache` | 32 | LRU of T5 encodings, keyed by SHA-256 of the description and negative description. |
| `bitrate` | `0.3 × w × h × 24` b/s | About 2.8 Mb/s at 768 × 512 (R3). |
| `device` | 0 | CUDA ordinal under `local-cuda`; CPU otherwise. |
| `gpu_lock` | none | A `GpuLock` shared with other local generators (R7). |
| `decode_tile` | auto | The layout function picks one tile up to the default maximum (R9). |

Image→video only: conditioning noise `image_cond_noise_scale` is **0.15**: not in candle-video or the 0.9.8 distilled YAML, so the default from Lightricks LTX-Video `ltx_video/inference.py`. It is applied before every step as `cond + 0.15 · noise · σ²` to the conditioned tokens only (R4). The first-frame MAE target is ≤ 8 (SC-002).

## GpuLock (in `mbr-imagegen::local::parts`)

- `GpuLock::new(Residency)`; `Residency::{Shared, Exclusive}`; `.with_wait(Duration)`.
- **States**: idle, or held by generator *g*. In `Exclusive` mode it also tracks a `resident` generator, which may be none.
- **acquire(g)**:
  - not free and no wait set: `Busy`;
  - free within the wait: held by *g*;
  - wait expired: `Busy`.
  If `Exclusive` and `resident ∉ {none, g}`, the lock calls the resident generator's releaser and waits for its acknowledgement, then sets `resident = g`.
- **release**: when the request ends (the guard drops), whatever the outcome.
- A generator joins the lock when it is built with it (`GpuLock::join`, giving a `GpuMember`). Its releaser sends `Release` to that generator's worker and returns a receiver that resolves once the models are dropped; `acquire` awaits it.
- **Invariant**: in `Exclusive` mode, at most one generator has models on the device while a request runs. A CPU test checks this with fake releasers.

## Generator lifecycle (both local generators)

```
building ─load ok─▶ ready ─generate─▶ running ─done/err─▶ ready
                      │  ▲                                  
              release()│  │lazy reload on next request (inside the lock)
                      ▼  │                                  
                    released
device lost (any state) ─▶ failed  (every call: Unreachable)
```

Out of memory returns the generator to `ready` after `device.synchronize()`, as in 022.
