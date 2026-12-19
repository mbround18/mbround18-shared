# Generating short clips on your own GPU with mbr-videogen

`LocalVideoGenerator` runs LTX-Video 0.9.8 2B distilled inside your process: no Python, no container, and no network once the model files are on disk. It implements the `VideoGenerator` port, so code written against the port, and tested with `MemVideoGenerator`, does not change. It makes a clip from a description (prompt→video) or animates a picture (image→video), and returns an MP4 (H.264) that plays in browsers.

## 1. The model licence

LTX-Video 0.9.8 is published under the **LTXV Open Weights License 0.X**, not an open-source licence. Read it before you ship anything built on it:

- It is free for any purpose, **except that organisations with $10M or more in annual revenue need a paid licence** from Lightricks.
- Its use restrictions (Attachment A) **must be passed on** as enforceable terms to anyone who uses the model through your product, for example in your terms of service.

The crate cannot check either point for you. `describe()` reports the licence name (`LTXV Open Weights License 0.X`) and a fingerprint of the loaded weights, so your product can show the terms and trace a clip back to its model. The crate's code is under the repository's licence. Its LTX port is adapted from `candle-video` and diffusers, both Apache-2.0; see the crate's `NOTICE`.

## 2. What you need

- An NVIDIA GPU with at least 24 GB of memory and compute capability 8.0 or newer (RTX 3090, 4090, A5000 and up). On a 24 GB card that also drives a display, about 21 GB is left.
- The CUDA toolkit at build time (`nvcc` on `PATH`) and the NVIDIA driver at run time.
- About 32 GB of RAM: the T5 text encoder runs on the CPU.
- About 10 GB of disk. One directory holds three files:

| File | What it is | Size |
|---|---|---|
| `ltxv-2b-0.9.8-distilled.safetensors` | transformer and VAE | 6.3 GB |
| `text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf` | T5-XXL encoder, quantised | 3.4 GB |
| `text_encoder_gguf/tokenizer.json` | T5 tokenizer | 1.4 MB |

`oxide-lab/LTX-Video-0.9.8-2B-distilled` on Hugging Face has this layout. The files may also sit at the top of the directory. Downloading is up to you: the crate never fetches anything.

## 3. Choose the features

| Feature | What it adds | Build cost |
|---|---|---|
| `mem` | `MemVideoGenerator`, a fake for tests | none |
| `testkit` | the conformance suite for any `VideoGenerator` | none |
| `local` | `LocalVideoGenerator` on the CPU (only practical for tests) | small |
| `local-cuda` | runs it on the GPU | a few minutes |
| `local-flash-attn` | fused attention: about 40 % faster | about 45 minutes the first time |
| `compose` | `Scene`: a picture from `mbr-imagegen`, then a clip (section 7) | none |

```toml
mbr-videogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "vX.Y.Z", features = ["local-flash-attn", "compose"] }
```

The flash-attention kernels compile once per build directory and are shared with `mbr-imagegen`. Set `CANDLE_FLASH_ATTN_BUILD_DIR` to a fixed path so `cargo clean` and new worktrees reuse them, and `CUDA_COMPUTE_CAP` (for example `86`) to build for your card only.

## 4. Wire it

```rust,no_run
use mbr_videogen::{CancellationToken, DynVideoGenerator, LocalVideoGenerator, VideoGenerator, VideoRequest};

async fn start() -> Result<DynVideoGenerator, Box<dyn std::error::Error>> {
    let local = LocalVideoGenerator::builder("/models/ltx-video-0.9.8-2b-distilled")
        .build(CancellationToken::new()) // loads every model; about 8 s
        .await?;
    let generator = DynVideoGenerator::new(local);

    // A description: 97 frames is about 4 s at 24 fps.
    let request = VideoRequest::new("a red fox trots through fresh snow", 768, 512, 97, 64 << 20).with_seed(7);
    let clip = generator.generate(request, CancellationToken::new()).await?;
    std::fs::write("fox.mp4", &clip.bytes)?;

    // A picture brought to life: the clip's first frame is the picture.
    let picture = bytes::Bytes::from(std::fs::read("stag.png")?);
    let request = VideoRequest::image_to_video(picture, "the stag lifts its head, mist drifting", 768, 512, 97, 64 << 20);
    let clip = generator.generate(request, CancellationToken::new()).await?;
    std::fs::write("stag.mp4", &clip.bytes)?;
    Ok(generator)
}
```

Load the generator once at start-up and share it; the models stay loaded until the last clone is dropped.

- **Sizes**: width and height are multiples of 32, at least 256, and at most `max_pixels` in all (768 × 512 by default). Anything else is `Invalid("size")`, reported before any GPU work.
- **Frames**: `8k + 1` (9, 17, …, 97), up to `max_frames` (97 by default). Any other count is `InvalidFrames`, whose message names the two nearest valid counts.
- **Pictures**: centre-cropped to the clip's shape and resized. The short side must be at least 256 pixels.
- **One job at a time**: a second `generate` while one is running returns `Busy` at once. Queue jobs in your own code.
- **Cancelling**: cancelling the token, or dropping the future, returns `Cancelled` at once. The GPU stops at the next denoising step or decode tile, at most about 2 s later, and the generator is `Busy` until then.
- **Seeds**: the same request and seed give the same bytes. Without a seed, one is drawn and reported in the result.
- **Frame rate**: the model always moves at 24 fps. Another `fps` (1 to 60) is written into the file only, so the same frames play faster or slower: 97 frames at 12 fps last 8 s in slow motion. Nothing is interpolated.
- **The description**: the distilled model works without guidance, so `negative_prompt` has no effect. The last 32 descriptions' encodings are kept (`encoding_cache`), so repeating one skips the text encoder.

## 5. Expect these timings

Measured on an RTX 3090 Ti, flash attention, with the models loaded and the description already encoded:

| Clip | Time | Peak GPU memory |
|---|---|---|
| 49 frames, 512 × 512 | 4.6 s | — |
| 97 frames, 768 × 512, from a description | 13.3 s | 16.9 GB |
| 97 frames, 768 × 512, from a picture | 13.3 s | 16.9 GB |

Peak memory includes the desktop's ~3 GB. Of the 13.3 s, denoising takes about 4.7 s, decoding about 5.6 s and MP4 encoding about 3 s. A new description adds the T5 encoder on the CPU: about 9 s for a sentence or two, about 12 s near its 128-token limit. Loading takes about 8 s.

Longer or larger clips run out of memory: 257 frames at 1216 × 704 fails with `OutOfMemory` after ~40 s, and the generator keeps working afterwards. Raise `max_frames` or `max_pixels` only if you have measured it on your card.

## 6. Sharing one GPU with mbr-imagegen

The image models (about 19 GB) and the video models (about 16 GB) do not fit on a 24 GB card together. Give both generators one `GpuLock`:

```rust,no_run
use std::time::Duration;
use mbr_imagegen::local::parts::{GpuLock, Residency};
use mbr_imagegen::LocalGenerator;
use mbr_videogen::{CancellationToken, LocalVideoGenerator};

async fn both() -> Result<(), Box<dyn std::error::Error>> {
    let lock = GpuLock::new(Residency::Exclusive).with_wait(Duration::from_secs(120));
    let images = LocalGenerator::builder("/models/z-image-turbo-bf16")
        .gpu_lock(lock.clone())
        .build(CancellationToken::new())
        .await?;
    let videos = LocalVideoGenerator::builder("/models/ltx-video-0.9.8-2b-distilled")
        .gpu_lock(lock)
        .build(CancellationToken::new())
        .await?;
    // Each request takes the GPU in turn; the other generator's models are released first.
    Ok(())
}
```

- **`Exclusive`**: only one generator's models are on the GPU. A request for the other kind waits up to `with_wait` for the current job, releases the resident models and loads its own. A switch costs a reload: about 8 s for the video models and a little more for the image ones. With strictly alternating requests (1024² pictures and 49-frame clips) each one took about 37 s, its own job included. The video generator keeps its T5 encoder and encoding cache in RAM across switches. Requests of the same kind in a row cost nothing extra.
- **`Shared`** (the default): both stay loaded and only their jobs take turns. Use it on cards with room for both (40 GB and up).
- Without a wait, a request that finds the GPU taken returns `Busy` at once.
- `release()` frees a generator's GPU memory by hand; the next request loads the models again.

If your traffic is mostly one kind, batch the other: every switch pays the reload.

## 7. Scenes and loops

Most clips you want are "this picture, doing this, for this long, on repeat". Feature `compose` makes that one call. A `Scene` takes two descriptions: what the first frame shows, made by the image generator at 1.5 × the clip size so it is sharp after cropping, and what happens, given to the video generator.

```rust,no_run
use std::time::Duration;
use mbr_imagegen::LocalGenerator;
use mbr_videogen::{CancellationToken, LocalVideoGenerator, Scene, SceneProgress};

async fn tavern(images: &LocalGenerator, videos: &LocalVideoGenerator) -> Result<(), mbr_videogen::VideoError> {
    let out = Scene::new(
        "She slowly lifts a steaming teacup to her lips, sips, lowers it and smiles. Behind her \
         patrons laugh and clink tankards, the bard strums a lute. Static camera.",
    )
    .picture_prompt(
        "A tiefling woman with curling ram horns and lavender skin at a worn oak table in a \
         bustling high-fantasy tavern, holding a steaming porcelain teacup. Painterly realism.",
    )
    .duration(Duration::from_secs(10))
    .looping()
    .candidates(3)
    .seed(17)
    .on_progress(|p| if let SceneProgress::Picture { index, of } = p { println!("picture {index}/{of}") })
    .render(images, videos, CancellationToken::new())
    .await?;
    std::fs::write("tavern.mp4", &out.clip.bytes).ok();
    Ok(())
}
```

- **Length.** `duration` is the length you get, at least: LTX makes `8k + 1` frames, so the count is rounded up. 10 s at 24 fps with a 1 s loop needs 264 frames, made as 265, and returns 241 frames (10.04 s).
- **Long clips.** More than 97 frames need `LocalVideoGeneratorBuilder::long_clips()` (up to 265 frames). That size was measured to fit a 24 GB card at 768 × 512; 1216 × 704 at 257 frames runs out of memory. Without it, the request is `TooLong` before any work.
- **Looping.** `looping()` cross-fades the last second into the first and drops it, so the last frame runs into the first. Ask for motion that returns to where it started ("lifts the cup, sips, lowers it") and a static camera: the cross-fade hides a small mismatch, not a camera move.
- **Candidates.** Candidate `i` uses seed `seed + i`. The default chooser takes the first; `choose(|pictures| ...)` picks one by index. To let a person pick, render the pictures with the image generator yourself and pass the chosen one with `picture(bytes)`.
- **Without a scene.** `VideoRequest::with_duration(d).with_loop(Duration::from_secs(1))` works on any `VideoGenerator`, `MemVideoGenerator` included.
- **Sharing the GPU.** Give both generators one `GpuLock` (section 6). A scene switches once: pictures, then the clip.

On an RTX 3090 Ti with flash attention and an `Exclusive` lock, the tavern scene above takes about 100 s in all:
- three 1152 × 768 pictures in 44 s (the first includes 26 s of warm-up);
- the switch to the video models and 265 frames in 58 s.

The seam measures at the 69th percentile of the clip's own frame-to-frame changes, so it does not show.

## 8. Errors

| Error | Code | When |
|---|---|---|
| `Invalid("size")`, `Invalid("fps")`, `Invalid("input picture")`, `Invalid("duration")`, `Invalid("loop")`, `InvalidFrames` | `other` | the rules above |
| `TooLong { max_frames }` | `other` | the clip needs more frames than `max_frames`; use `long_clips()` or a shorter clip |
| `Invalid("candidates")`, `Invalid("chosen candidate")`, `Invalid("picture generator")` | `other` | a scene asked for 0 or over 8 candidates, the chooser's index is out of range, or `render_video` was called on a scene that must make a picture |
| `Refused` | `workflow_refused` | the image generator refused a scene's picture |
| `Busy` | `other` | another job is running, or the GPU lock was not free in time |
| `Cancelled` | `cancelled` | the token was cancelled |
| `OutOfMemory` | `out_of_memory` | the GPU ran out; a smaller clip works |
| `Unreachable` | `generator_unreachable` | the GPU was lost or the worker stopped; build a new generator |
| `BadOutput` | `bad_output` | the clip is over `max_bytes`, or the input is not a picture |

The codes are the same as `mbr-imagegen`'s, so one job queue can handle both. `LoadError` from `build` names the missing or broken part (`MissingFile("transformer weights")`), never a path.

## 9. Testing

Code that uses the port is tested with `MemVideoGenerator`, which returns a real 9-frame MP4 at once, and `testkit::conformance`. No GPU is needed. The crate's own GPU tests run by hand:

```sh
MBR_VIDEOGEN_MODEL_DIR=~/models/ltx-video-0.9.8-2b-distilled \
MBR_IMAGEGEN_MODEL_DIR=~/models/z-image-turbo-bf16 \
CANDLE_FLASH_ATTN_BUILD_DIR=~/.cache/candle-fa make test-gpu
```

They print timings and peak memory as `LEDGER` lines, and write clips to `target/videogen-gpu/`. The image→video test reads the picture that `mbr-imagegen`'s GPU tests write, so run those first (`make test-gpu` does).
