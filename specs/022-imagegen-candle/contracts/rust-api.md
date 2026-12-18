# Contract: public API added to mbr-imagegen (022)

Nothing existing changes. Everything below is additive and feature-gated.

## Features

```toml
[features]
## `LocalGenerator`: in-process Z-Image-Turbo (CPU build; add `local-cuda` for a GPU).
local = ["dep:candle-core", "dep:candle-nn", "dep:candle-transformers", "dep:tokenizers",
         "dep:image", "dep:safetensors", "dep:half", "dep:rand_chacha", "dep:lru", "dep:sha2"]
## CUDA support for `local` (needs the CUDA toolkit at build time).
local-cuda = ["local", "candle-core/cuda", "candle-nn/cuda", "candle-transformers/cuda"]
## Fused (flash) attention for `local-cuda` (~45 min first build; set CANDLE_FLASH_ATTN_BUILD_DIR to cache).
local-flash-attn = ["local-cuda", "dep:candle-flash-attn"]
## `Upscaler`: tiled upscale-and-refine using a `LocalGenerator`'s models.
upscale = ["local"]
```

## Types (feature `local`)

```rust
pub struct LocalGenerator { /* Clone: Arc inside */ }

impl LocalGenerator {
    pub fn builder(model_dir: impl Into<PathBuf>) -> LocalGeneratorBuilder;
}

pub struct LocalGeneratorBuilder { /* fields from data-model LocalSettings */ }

impl LocalGeneratorBuilder {
    pub fn steps(self, steps: u32) -> Self;               // default 9
    pub fn max_size(self, px: u32) -> Self;               // default 1280
    pub fn text_encoder(self, mode: TextEncoderMode) -> Self; // default PerRequest
    pub fn encoding_cache(self, entries: usize) -> Self;  // default 32
    pub fn device(self, ordinal: usize) -> Self;          // default 0
    /// Loads every model on the worker thread. Blocking work runs off the async runtime.
    pub async fn build(self, cancel: CancellationToken) -> Result<LocalGenerator, LoadError>;
}

#[non_exhaustive]
pub enum TextEncoderMode { Resident, PerRequest }

impl ImageGenerator for LocalGenerator { /* describe, health, generate */ }
// describe(): adapter = "local-zimage", model_label = "z-image-turbo",
//             workflow_fingerprint = Some(model fingerprint)

#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    MissingFile(&'static str),
    BadWeights(String),
    Device(String),
    Cancelled,
}

/// Writes a bf16 copy of `src`'s transformer shards into `dst` (configs linked or copied).
/// Streams one tensor at a time on the CPU.
pub fn convert_to_bf16(src: &Path, dst: &Path) -> Result<ConvertReport, LoadError>;

pub struct ConvertReport { pub tensors: usize, pub bytes_written: u64 }
```

## Types (feature `upscale`)

```rust
pub struct Upscaler { /* shares the LocalGenerator's worker */ }

impl LocalGenerator {
    pub fn upscaler(&self) -> Upscaler; // max_upscale_size 8192
}

impl Upscaler {
    pub fn max_size(self, px: u32) -> Self;
    pub async fn upscale(&self, req: UpscaleRequest, cancel: CancellationToken)
        -> Result<GeneratedImage, GenerateError>;
}

#[non_exhaustive]
pub struct UpscaleRequest { /* data-model fields; constructor + setters */ }

impl UpscaleRequest {
    pub fn new(image: Bytes, width: u32, height: u32, prompt: impl Into<String>) -> Self;
    pub fn strength(self, s: RefineStrength) -> Self;
    pub fn refine_prompt(self, p: impl Into<String>) -> Self;
    pub fn seed(self, seed: u64) -> Self;
    pub fn max_bytes(self, n: u64) -> Self;
    pub fn run_label(self, l: impl Into<String>) -> Self;
}

#[non_exhaustive]
pub enum RefineStrength { Light, Medium, Strong, EntryStep(u32) }
```

## Error mapping

| Situation | Error | Code |
|---|---|---|
| Size not a multiple of 16, < 256, > max; bad upscale target or aspect | `GenerateError::Invalid("size")` / `Invalid("upscale target")` | `other` |
| Another job running on this generator | `GenerateError::Busy` | `other` |
| Token cancelled | `GenerateError::Cancelled` | `cancelled` |
| CUDA out of memory | `GenerateError::OutOfMemory` | `out_of_memory` |
| Device lost, worker gone | `GenerateError::Unreachable` | `generator_unreachable` |
| PNG over the byte cap; undecodable upscale input | `GenerateError::BadOutput(..)` | `bad_output` |

Messages never contain a description, a refine description or a full path.

## Tracing

| Name | Kind | Fields |
|---|---|---|
| `imagegen.local.load` | span | `device`, `text_encoder_mode`, `load_ms` |
| `imagegen.generate` | span (existing) | `adapter`, `width`, `height`, `steps` |
| `imagegen.local.step` | debug event | `step`, `steps`, `ms` |
| `imagegen.upscale` | span | `stages`, `target_w`, `target_h`, `strength` |
| `imagegen.upscale.tile` | debug event | `stage`, `step`, `tile`, `tiles`, `ms` |
| `imagegen.local.truncated` | warn event | `tokens`, `limit` (no text) |
