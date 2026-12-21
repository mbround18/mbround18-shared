# Public API changes: Wan 2.2 adapter

## New (feature `wan`)

```rust
pub struct WanVideoGenerator { /* … */ }
impl WanVideoGenerator {
    pub fn builder(model_dir: impl Into<PathBuf>) -> WanVideoGeneratorBuilder;
}
impl VideoGenerator for WanVideoGenerator { /* describe, health, generate */ }

pub struct WanVideoGeneratorBuilder { /* … */ }
impl WanVideoGeneratorBuilder {
    pub fn gpu_lock(self, lock: GpuLock) -> Self;
    pub fn tier(self, tier: VideoTier) -> Self;      // Final; others refused at build
    pub fn max_pixels(self, px: u32) -> Self;
    pub fn offload(self, on: bool) -> Self;          // move the DiT off the card while decoding
    pub fn finish(self) -> Result<WanVideoGenerator>;
}
pub const WAN_MODEL: &str = "Wan 2.2 TI2V-5B";
```

## Unchanged

`VideoGenerator`, `VideoRequest`, `GeneratedClip`, `VideoGeneratorInfo`, `GenerateError` and its codes, `Scene`, looping. A request's frame count follows the generator's frame step; requests that ask for exact frames that aren't `4k + 1` are refused with `Invalid("frames")` by Wan, as non-`8k + 1` counts are by LTX.

## Features

```toml
wan = ["local", "dep:…"]   # only what Wan adds beyond `local`
```

## Spans

`videogen.generate` records `model = "Wan 2.2 TI2V-5B"`; new child spans `videogen.wan.encode_text` (cached or not), `videogen.wan.denoise` (steps), `videogen.wan.decode` (tiles).
