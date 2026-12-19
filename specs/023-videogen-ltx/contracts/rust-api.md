# Contract: Rust API (spec 023)

Public items added by this spec. Builders return `Self` and are `#[must_use]`. Every public item has docs.

## `mbr-videogen` core (no features)

```rust
pub trait VideoGenerator: Send + Sync {
    fn describe(&self) -> VideoGeneratorInfo;
    fn health(&self) -> impl Future<Output = Result<()>> + Send;
    fn generate(&self, req: VideoRequest, cancel: CancellationToken)
        -> impl Future<Output = Result<GeneratedClip>> + Send;
}

pub trait VideoGeneratorDyn: Send + Sync { /* boxed forms, blanket impl, as in mbr-imagegen */ }
#[derive(Clone)] pub struct DynVideoGenerator(/* Arc<dyn VideoGeneratorDyn> */);
impl DynVideoGenerator {
    pub fn new(g: impl VideoGenerator + 'static) -> Self;
}
impl VideoGenerator for DynVideoGenerator { /* … */ }
// impl mbr_health::HealthCheck for DynVideoGenerator, named "videogen" (as imagegen does, no feature).

#[derive(Clone)]
pub struct VideoRequest { /* fields per data-model.md; Debug redacts prompt, negative prompt, image */ }
impl VideoRequest {
    pub fn new(prompt: impl Into<String>, width: u32, height: u32, frames: u32, max_bytes: u64) -> Self; // fps 24
    pub fn image_to_video(image: Bytes, prompt: impl Into<String>, width: u32, height: u32, frames: u32, max_bytes: u64) -> Self;
    pub fn with_negative_prompt(self, s: impl Into<String>) -> Self;
    pub const fn with_fps(self, fps: u32) -> Self;
    pub const fn with_seed(self, seed: u64) -> Self;
    pub fn with_run_label(self, s: impl Into<String>) -> Self;
    pub const fn with_raw_frames(self) -> Self;
    pub fn validate(&self) -> Result<(), VideoError>;   // port-level rules only
}

pub struct GeneratedClip { pub bytes: Bytes, pub content_type: &'static str, pub frames: u32,
    pub fps: u32, pub width: u32, pub height: u32, pub seed: u64, pub raw_frames: Option<Vec<Bytes>> }

pub struct VideoGeneratorInfo { pub adapter: &'static str, pub model: String,
    pub licence: String, pub fingerprint: String }

#[non_exhaustive] #[derive(Debug, thiserror::Error)]
pub enum VideoError { Unreachable, Busy, OutOfMemory, Timeout, Cancelled, BadOutput(String),
    Protocol(String), Invalid(&'static str), InvalidFrames { requested: u32, below: u32, above: u32 } }
impl VideoError { pub const fn code(&self) -> &'static str; }
pub type Result<T, E = VideoError> = std::result::Result<T, E>;
pub use tokio_util::sync::CancellationToken;
```

## Feature `mem`

```rust
pub struct MemVideoGenerator;            // Clone; fixed 9-frame 64×64 MP4, embedded as bytes
impl MemVideoGenerator {
    pub fn new() -> Self;
    pub fn delay(self, d: Duration) -> Self;   // honours cancel while waiting
    pub fn fail_with(self, e: fn() -> VideoError) -> Self;   // generate fails
    pub fn unhealthy(self) -> Self;            // health → Unreachable
    pub fn calls(&self) -> usize;
}
```

The fixture clip is a real H.264 MP4, made once by the encoder test and checked in, so the mem adapter needs no encoder dependency.

## Feature `testkit`

```rust
pub async fn conformance<G: VideoGenerator>(make: impl Fn() -> G);   // run_happy_path on make()
pub async fn run_happy_path<G: VideoGenerator>(g: &G);  // describe stable, health, shape, seed, max_bytes, zero fields, pre-cancel
pub async fn cancels_promptly<G: VideoGenerator>(g: &G); // slow generator: Cancelled ≤ 100 ms after a 20 ms cancel
pub async fn fails_with<G: VideoGenerator>(g: &G, code: &str);
pub async fn health_is_up<G: VideoGenerator>(g: &G);
pub async fn health_is_down<G: VideoGenerator>(g: &G);
```

## Features `local`, `local-cuda`, `local-flash-attn`

```rust
pub struct LocalVideoGenerator;   // Clone (Arc inside)
impl LocalVideoGenerator {
    pub fn builder(model_dir: impl Into<PathBuf>) -> LocalVideoGeneratorBuilder;
    pub async fn release(&self) -> Result<()>;     // drop models; next request reloads
}
impl VideoGenerator for LocalVideoGenerator { /* adapter "local-ltx" */ }

pub struct LocalVideoGeneratorBuilder;
impl LocalVideoGeneratorBuilder {
    pub const fn steps(self, n: u32) -> Self;
    pub const fn max_pixels(self, n: u32) -> Self;
    pub const fn max_frames(self, n: u32) -> Self;   // must be 8n+1, checked in build
    pub const fn encoding_cache(self, n: usize) -> Self;
    pub const fn bitrate(self, bits_per_second: u32) -> Self;
    pub const fn device(self, ordinal: usize) -> Self;
    pub fn gpu_lock(self, lock: mbr_imagegen::local::parts::GpuLock) -> Self;
    pub async fn build(self, cancel: CancellationToken) -> Result<LocalVideoGenerator, LoadError>;
}
pub use mbr_imagegen::local::LoadError;

// CPU-safe helpers, public for consumers that pre-check:
pub fn nearest_frame_counts(n: u32) -> (u32, u32);
pub fn encode_mp4(frames: &[RgbFrame<'_>], fps: u32, bitrate: u32, max_bytes: u64) -> Result<Bytes>;
pub struct RgbFrame<'a> { pub width: u32, pub height: u32, pub data: &'a [u8] }
```

## Additions to `mbr-imagegen` (feature `local`)

```rust
pub mod local::parts {          // building blocks for sibling local generators
    pub struct GpuLock;         // Clone
    pub enum Residency { Shared, Exclusive }   // #[non_exhaustive]
    impl GpuLock {
        pub fn new(r: Residency) -> Self;
        pub fn with_wait(self, d: Duration) -> Self;
        pub fn residency(&self) -> Residency;
        // A generator joins once, at build time. `releaser` asks its worker to drop its
        // models and returns a receiver that resolves once they are gone (None: worker gone).
        pub fn join(&self, releaser: impl Fn() -> Option<oneshot::Receiver<()>>
            + Send + Sync + 'static) -> GpuMember;
    }
    pub struct GpuMember;       // dropping it leaves the lock
    impl GpuMember {
        pub async fn acquire(&self) -> Result<GpuGuard, GenerateError>;  // Busy past the wait
        pub fn released(&self); // this generator dropped its models on its own
    }
    pub struct GpuGuard;        // held for one job; drop frees the lock
    // Re-exported crate pieces, made pub: load_tensors, fingerprint, open_device,
    // map_device_error, is_device_loss, Tile, TileLayout, noise
}
impl LocalGeneratorBuilder { pub fn gpu_lock(self, lock: GpuLock) -> Self; }
impl LocalGenerator { pub async fn release(&self) -> Result<()>; }
```

Both additions are new items: no breaking change to `mbr-imagegen`. Existing behaviour without a lock is unchanged.
