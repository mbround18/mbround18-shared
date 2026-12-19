# Contract: public Rust API added by spec 024

## Core (`mbr_videogen`, no feature)

```rust
impl VideoRequest {
    pub fn with_duration(self, d: Duration) -> Self;   // also sets frames = ceil(d × fps)
    pub fn with_loop(self, crossfade: Duration) -> Self;
    pub fn plan(&self) -> Result<ClipPlan, VideoError>;
}

#[non_exhaustive]
pub struct ClipPlan { pub keep: u32, pub crossfade: u32, pub make_at_least: u32, pub strict: bool }
impl ClipPlan { pub fn result_frames(&self, made: u32) -> u32; } // made − crossfade

pub fn crossfade_loop<F: AsRef<[u8]>>(frames: &[F], crossfade: usize) -> Vec<Vec<u8>>;

impl GeneratedClip { pub fn duration(&self) -> Duration; }

pub enum VideoError { /* … */ Refused(String), TooLong { max_frames: u32 } }
```

## Testkit

- `loops_to_length(&g)`: 1 s at 24 fps with a 0.25 s loop. The result has at least 24 frames, `duration() ≥ 1 s`, and `raw_frames` (when asked) has `frames` entries.
- It is added to `conformance`.

## Local

- `LocalVideoGeneratorBuilder::long_clips(self) -> Self`: `max_frames(265)`.
- Requests over the maximum fail with `TooLong`, before any GPU work.

## Compose (`feature = "compose"`)

```rust
pub struct Scene { /* builder */ }
impl Scene {
    pub fn new(motion: impl Into<String>) -> Self;
    pub fn picture_prompt(self, scene: impl Into<String>) -> Self;
    pub fn picture(self, png: Bytes) -> Self;
    pub fn negative_prompt(self, text: impl Into<String>) -> Self;
    pub fn size(self, width: u32, height: u32) -> Self;
    pub fn picture_size(self, width: u32, height: u32) -> Self;
    pub fn duration(self, d: Duration) -> Self;
    pub fn looping(self) -> Self;                 // 1 s cross-fade
    pub fn crossfade(self, d: Duration) -> Self;
    pub fn fps(self, fps: u32) -> Self;
    pub fn candidates(self, n: u32) -> Self;
    pub fn choose(self, f: impl Fn(&[GeneratedImage]) -> usize + Send + Sync + 'static) -> Self;
    pub fn seed(self, seed: u64) -> Self;
    pub fn on_progress(self, f: impl Fn(SceneProgress) + Send + Sync + 'static) -> Self;
    pub async fn render<I: ImageGenerator, V: VideoGenerator>(&self, images: &I, videos: &V, cancel: CancellationToken) -> Result<SceneClip, VideoError>;
    pub async fn render_video<V: VideoGenerator>(&self, videos: &V, cancel: CancellationToken) -> Result<SceneClip, VideoError>;
}

#[non_exhaustive] pub enum SceneProgress { Picture { index: u32, of: u32 }, Chosen { index: usize }, Animating, Done }
#[non_exhaustive] pub struct SceneClip { pub clip: GeneratedClip, pub picture: Option<Bytes>, pub candidates: Vec<GeneratedImage>, pub chosen: Option<usize>, pub seed: u64 }
impl From<mbr_imagegen::GenerateError> for VideoError;
```

`render_video` on a scene with a picture prompt and no supplied picture fails with `Invalid("picture generator")`.

The `videogen.scene` span carries `candidates`, `chosen`, `frames`, `seed` and `outcome`, and never the descriptions.
