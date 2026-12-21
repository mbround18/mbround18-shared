# Data model: Wan 2.2 adapter

## WanVideoGenerator (public)

Built with `WanVideoGenerator::builder(model_dir)`: `.gpu_lock(GpuLock)`, `.tier(VideoTier)` (only `Final` unless a preview is measured, FR-006), `.max_pixels(u32)`, `.offload(bool)` (default false, R4), `.finish() -> Result<Self>`. Implements `VideoGenerator`.

`describe()` → `VideoGeneratorInfo { adapter: "local-wan", model: "Wan 2.2 TI2V-5B", licence: "Apache-2.0", fingerprint, tier }`.

## WanFiles (crate-private)

The expected files and their SHA-256 (from the spike's verified list): three DiT shards and their index, `models_t5_umt5-xxl-enc-bf16.pth`, `Wan2.2_VAE.pth`, `google/umt5-xxl/tokenizer.json`. Missing or mismatched → `GenerateError` naming the file.

## WanConfig (crate-private, const)

From `config.json`: `dim` 3072, `ffn_dim` 14336, `num_heads` 24, `num_layers` 30, `in_dim` 48, `out_dim` 48, `freq_dim` 256, `text_len` 512, `eps` 1e-6; patch (1, 2, 2); VAE stride (4, 16, 16); sampling: 50 steps, shift 5.0, guidance 5.0, UniPC `bh2` order 2; frame step 4; fps 24.

## FamilySettings (crate-private, replaces fixed 8k + 1)

`frame_step` (LTX 8, Wan 4), `side_multiple` (LTX 32, Wan 32), `max_frames`, `max_pixels`, `default_size`. Used by request validation and by the duration-to-frames rule.

## Pipeline (crate-private trait)

`load(device)`, `release()`, `render(job, cancel, progress) -> frames`. LTX's pipeline and Wan's pipeline implement it; the worker drives either.

## Wan job phases

```text
validate → [encode prompt with umT5 if not cached → release umT5] → [encode still with VAE (i2v)]
        → 50 × (DiT cond + uncond as a batch → guidance → UniPC step) → tiled VAE decode → encode MP4
cancel is checked between phases and after every step
```

## Clip provenance

Unchanged types: `GeneratedClip.model` = "Wan 2.2 TI2V-5B", `tier` = `Final`.
