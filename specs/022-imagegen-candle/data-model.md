# Data Model: mbr-imagegen local GPU generator and tiled upscaler (022)

Existing types from spec 019 (`GenerateRequest`, `GeneratedImage`, `GeneratorInfo`, `GenerateError`, `CancellationToken`) are reused unchanged.

## LocalSettings

| Field | Type | Default | Rules |
|---|---|---|---|
| `model_dir` | path | required | Must contain `tokenizer/tokenizer.json`, `text_encoder/{config.json, model-*.safetensors}`, `transformer/{config.json, diffusion_pytorch_model-*.safetensors}`, `vae/{config.json, diffusion_pytorch_model.safetensors}`. |
| `steps` | u32 | 9 | 1–50. 6 is the documented fast preset. |
| `max_size` | u32 | 1280 | Multiple of 16, ≥ 256. |
| `text_encoder` | `TextEncoderMode` | `PerRequest` | `Resident` or `PerRequest`. |
| `encoding_cache` | usize | 32 | 0 disables the cache. |
| `device` | usize | 0 | CUDA ordinal; ignored without `local-cuda` (CPU). |
| `decode_tile` | u32 | 64 | Latent px; 512 image px. Overlap is a quarter of the tile. |

## Size validation (generate)

- `width % 16 == 0 && height % 16 == 0`
- `256 <= width, height <= max_size`
- Failure: `GenerateError::Invalid("size")`, before any GPU work.

## UpscaleRequest

| Field | Type | Default | Rules |
|---|---|---|---|
| `image` | bytes | required | PNG or JPEG; decoded to RGB. |
| `width`, `height` | u32 | required | Larger than the input on both sides; multiples of 16; ≤ `max_upscale_size`; aspect ratio within 1 % of the input's. |
| `strength` | `RefineStrength` | `Medium` | `Light` (entry step 6 of 9, sigma 0.335), `Medium` (5, 0.446), `Strong` (4, 0.557), or `EntryStep(n)` with `1 <= n < steps`. |
| `prompt` | string | required | The whole-scene description. |
| `refine_prompt` | option string | none | Used for every tile instead of `prompt` when set. |
| `seed` | option u64 | generated | Reported in the result. |
| `max_bytes` | u64 | required | As in `GenerateRequest`. |
| `run_label` | string | required | For tracing only. |

`max_upscale_size` is an `Upscaler` setting, default 8192 (the model's position limit is 512 patches = 8192 px per side).

## Stage plan (derived)

From the input size to the target, each stage at most doubles the longer side; the last stage lands exactly on the target. Example: 1024 → 4096 gives stages 2048, 4096.

## TileLayout (derived, pure)

| Field | Meaning |
|---|---|
| `extent` | (h, w) of the grid in latent px |
| `tile` | tile side in latent px (clamped to the extent) |
| `overlap` | latent px shared with a neighbour; `< tile / 2` |
| `origins` | (y, x) of each tile; the last tile on each axis is flush with the edge |

Weights: per axis, `min(1, (i + 0.5) / overlap)` on an edge that has a neighbour, mirrored on the far edge, 1 elsewhere; the 2-D weight is the product. Every pixel's summed weight is > 0; normalised weights sum to 1.

## RefineSchedule (derived, pure)

The scheduler's sigmas for `steps` with the dynamic shift for one refine tile's token count; `entry_step` gives `sigma_start = sigmas[entry_step]`. Skipped steps advance the schedule without changing the latent.

## Model fingerprint

`sha256(for each weight file in path order: relative name, 0x00, size as u64 LE, header bytes)`, hex, first 16 chars shown in `GeneratorInfo::workflow_fingerprint`.

## Worker states

`Loading → Ready ⇄ Busy`; `Ready/Busy → Failed` on a device loss (health reports down; a rebuild is needed). A cancelled or out-of-memory job returns the worker to `Ready`.

## LoadError (new, `#[non_exhaustive]`)

| Variant | When |
|---|---|
| `MissingFile(&'static str)` | A required part is absent; names the part (`"transformer weights"`), never the path. |
| `BadWeights(String)` | A header or tensor cannot be read or does not match the config. |
| `Device(String)` | The GPU cannot be opened. |
| `Cancelled` | The token was already cancelled before loading began. |
