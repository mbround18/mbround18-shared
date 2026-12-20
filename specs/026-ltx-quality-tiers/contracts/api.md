# Contract: public API changes for tiers

## Core (`mbr-videogen`, no features)

```rust
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoTier { Draft, Preview, Final }

impl VideoTier {
    pub const fn as_str(self) -> &'static str;          // "draft" | "preview" | "final"
}
impl std::str::FromStr for VideoTier { type Err = VideoError; } // Invalid("tier")
impl std::fmt::Display for VideoTier;

impl VideoRequest {
    pub tier: Option<VideoTier>;                          // new field
    pub const fn with_tier(self, tier: VideoTier) -> Self;
}
impl GeneratedClip {
    pub tier: Option<VideoTier>;                          // new field
    pub model: String;                                    // new field
}
impl VideoGeneratorInfo {
    pub tier: Option<VideoTier>;                          // new field
}
```

**Behaviour every adapter follows:**
- `clip.tier` is the tier that rendered the clip: the request's override if set, otherwise the generator's default.
- An adapter without tiers sets `clip.tier = None` and `info.tier = None`, and ignores overrides.

## `mem`

```rust
impl MemVideoGenerator {
    pub fn tier(self, tier: VideoTier) -> Self;                   // default tier (default: none)
    pub fn tier_max_frames(self, tier: VideoTier, frames: u32) -> Self; // per-tier limit
}
```

Clips report `model = "mem"` and the resolved tier. When no default is set and the request has no override, `tier` is `None`.

## `testkit`

When `describe().tier` is `Some`, `run_happy_path` also checks two things:
- a request without an override returns `clip.tier == info.tier`;
- a request with each other tier returns that tier.

## `local`

```rust
impl LocalVideoGeneratorBuilder {
    pub const fn tier(self, tier: VideoTier) -> Self;   // default tier (default: Draft = 2B)
}
pub const PREVIEW_STEPS: u32;                           // from spike 025 chunk 3
pub const MODEL_2B: &str;  pub const MODEL_13B: &str;   // replace MODEL (kept as a deprecated alias of MODEL_2B)
pub const WEIGHTS_FILE_13B: &str;                       // "ltxv-13b-0.9.8-distilled-fp8.safetensors"
```

**Building:**
- `build()` verifies the default tier's files only.
- A missing default file is `LoadError::MissingFile("13B transformer weights")`, or the existing label for the 2B.

**Generating:**
- A request for a tier whose file is missing is `VideoError::Refused("the 13B weights are not installed")`.
- Over the limits of the tier that serves it: `TooLong`, `InvalidFrames` or `InvalidSize`, as today.

## `compose`

```rust
impl Scene { pub fn tier(self, tier: VideoTier) -> Self; }  // sets every clip request's tier
```

## `mbr-imagegen` (`local::parts`)

```rust
/// As load_tensors, but F8_E4M3 tensors stay as their stored bytes (DType::U8).
pub fn load_tensors_raw_fp8(paths: &[PathBuf], dtype: DType, device: &Device)
    -> Result<(HashMap<String, Tensor>, usize), LoadError>;
```

`load_tensors` itself refuses `F8_E4M3` with `BadWeights`, so it never mis-converts.
