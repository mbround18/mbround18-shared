# mbr-videogen

One short clip for a description, or for a picture and a description, behind one port: an in-process LTX-Video generator for a local NVIDIA GPU, and an in-memory generator for tests. The port has the same shape and the same error codes as `mbr-imagegen`'s.

```toml
[dependencies]
mbr-videogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["local-flash-attn"] }

[dev-dependencies]
mbr-videogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["mem", "testkit"] }
```

## Purpose

`VideoGenerator` is the port: `describe()`, `health()` and `generate(request, cancel)`. A clip comes back as an H.264 MP4 that plays in every current browser. `DynVideoGenerator` is the cloneable handle for app state and an `mbr-health` check named `videogen`. Errors carry a stable code (`VideoError::code()`, the same strings as `mbr-imagegen`) and never the description or the picture.

## When not to use

- Hosted video APIs or other models: implement `VideoGenerator` yourself and run `testkit` against it.
- Long clips: the local model makes up to 97 frames (about 4 s at 24 fps).
- Job queues, storage and serving: those belong to the consumer.

## Features

| Feature | Adds |
|---|---|
| `mem` | `MemVideoGenerator`: a fixed 9-frame 64 × 64 MP4, with delay, failure and unhealthy switches |
| `testkit` | `testkit`: the conformance checks every adapter must pass |
| `local` | `LocalVideoGenerator`: LTX-Video 0.9.8 2B distilled in-process (CPU build; tests only), and the MP4 encoder |
| `local-cuda` | `local` on an NVIDIA GPU (needs the CUDA toolkit to build) |
| `local-flash-attn` | fused attention for `local-cuda`; the first build takes about 45 minutes |
| `models` | `LocalVideoGenerator::from_store`: the LTX models the tiers need from an `mbr-models` store, downloaded on first use |
| `compose` | `Scene`: a first picture from any `mbr-imagegen` generator, animated by any video generator |

None is on by default. The port needs no feature.

## Wiring example

```rust,no_run
use mbr_videogen::{CancellationToken, DynVideoGenerator, VideoGenerator, VideoRequest};

async fn animate(generator: DynVideoGenerator) -> Result<(), Box<dyn std::error::Error>> {
    let request = VideoRequest::new("a fox runs through fresh snow", 768, 512, 97, 32 << 20)
        .with_seed(7)
        .with_run_label("job-42");
    let cancel = CancellationToken::new(); // cancel() stops only this run
    match generator.generate(request, cancel).await {
        Ok(clip) => std::fs::write("fox.mp4", &clip.bytes)?, // clip.content_type == "video/mp4"
        Err(e) => eprintln!("no clip: {} ({e})", e.code()), // stable code, no description in the text
    }
    Ok(())
}
```

## Scenes and loops

Describe the first frame and the motion separately; the scene makes the picture, then a 10 s
clip that plays seamlessly on repeat:

```rust,no_run
use std::time::Duration;
use mbr_imagegen::LocalGenerator;
use mbr_videogen::{CancellationToken, LocalVideoGenerator, Scene};

async fn tavern(images: &LocalGenerator, videos: &LocalVideoGenerator) -> Result<(), mbr_videogen::VideoError> {
    let out = Scene::new("she lifts the teacup, sips and smiles; the tavern bustles; static camera")
        .picture_prompt("a tiefling with ram horns drinking tea in a bustling fantasy tavern")
        .duration(Duration::from_secs(10))
        .looping() // 1 s cross-fade from the end into the start
        .candidates(3) // three pictures; .choose(|c| ...) picks one (default: the first)
        .render(images, videos, CancellationToken::new())
        .await?;
    std::fs::write("tavern.mp4", &out.clip.bytes).ok();
    Ok(())
}
```

Without a scene: `VideoRequest::with_duration(d)` and `with_loop(crossfade)` work on any
generator. Clips over 97 frames need `LocalVideoGeneratorBuilder::long_clips()` (265 frames).

## Quality tiers

The local generator offers three tiers: `Draft` (the 2B, about 27 s for 5 s of video),
`Preview` (the 13B with fewer steps, which keeps the final's shot) and `Final` (the 13B,
about 61 s). Set a default on the builder and override it per request:

```rust,no_run
use mbr_videogen::{CancellationToken, LocalVideoGenerator, VideoGenerator, VideoRequest, VideoTier};

async fn render(dir: &str, still: bytes::Bytes) -> Result<(), Box<dyn std::error::Error>> {
    let videos = LocalVideoGenerator::builder(dir).tier(VideoTier::Final).max_frames(121)
        .build(CancellationToken::new()).await?;
    let shot = VideoRequest::image_to_video(still, "she lifts the cup", 768, 512, 121, 64 << 20).with_seed(17);
    let preview = videos.generate(shot.clone().with_tier(VideoTier::Preview), CancellationToken::new()).await?;
    let fin = videos.generate(shot, CancellationToken::new()).await?;
    assert_eq!((preview.tier, fin.tier), (Some(VideoTier::Preview), Some(VideoTier::Final)));
    Ok(())
}
```

Only the default tier's model must be downloaded; the 13B is Lightricks' official fp8 file.
See the guide's "Quality tiers" section for the files, timings and what each tier predicts.

## Local GPU

```rust,no_run
use mbr_videogen::{CancellationToken, DynVideoGenerator, LocalVideoGenerator, VideoGenerator, VideoRequest};

async fn start(model_dir: &str, picture: bytes::Bytes) -> Result<DynVideoGenerator, Box<dyn std::error::Error>> {
    let local = LocalVideoGenerator::builder(model_dir) // the LTX weights, T5 GGUF and tokenizer
        .build(CancellationToken::new()) // loads the models: about 8 s
        .await?;
    let generator = DynVideoGenerator::new(local);
    // Animate a picture: the clip's first frame is the picture, centre-cropped to 768 × 512.
    let request = VideoRequest::image_to_video(picture, "mist drifts, the stag lifts its head", 768, 512, 97, 64 << 20);
    let clip = generator.generate(request, CancellationToken::new()).await?; // about 13 s on an RTX 3090 Ti
    std::fs::write("stag.mp4", &clip.bytes)?;
    Ok(generator)
}
```

Sides are multiples of 32, frames are `8k + 1` up to 97 (265 with `long_clips()`; a duration or a loop rounds up for you), one job runs at a time (`Busy` otherwise), and a cancel stops the GPU within one step. To share one GPU with `mbr-imagegen`, give both builders the same `GpuLock`. See [docs/guides/videogen-local.md](../../docs/guides/videogen-local.md) for the model files, the licence, the timings and the GPU sharing.

## Testing

```rust,no_run
use std::time::Duration;
use mbr_videogen::{CancellationToken, MemVideoGenerator, VideoError, VideoGenerator, VideoRequest, testkit};

async fn worker_handles_out_of_memory() {
    let generator = MemVideoGenerator::new().fail_with(|| VideoError::OutOfMemory); // or .delay(..), .unhealthy()
    let request = VideoRequest::new("x", 512, 512, 9, 1 << 20);
    let result = generator.generate(request, CancellationToken::new()).await;
    assert_eq!(result.map(|_| ()), Err(VideoError::OutOfMemory));

    // Your own adapter: run the same checks the shipped ones pass.
    testkit::conformance(MemVideoGenerator::new).await;
    testkit::cancels_promptly(&MemVideoGenerator::new().delay(Duration::MAX)).await;
}
```

## Licence

The crate is under the workspace licence. `src/local/ltx/` is adapted from `candle-video` and Hugging Face `diffusers` (Apache-2.0); see `NOTICE`. The LTX-Video weights are under the LTXV Open Weights License, which `describe()` reports; read it before you use the model.
