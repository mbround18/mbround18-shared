## Purpose
Video-generation port with an in-process LTX-Video 0.9.8 2B distilled generator for a local NVIDIA GPU and an in-memory generator. `VideoGenerator` has `describe()` (adapter, model, licence, fingerprint), `health()` and `generate(VideoRequest, CancellationToken) -> GeneratedClip`. A `VideoRequest` carries the description, the negative description, an optional picture (`image_to_video`), the width, the height, the frame count, `fps` (default 24, 1 to 60), an optional seed, a run label, `max_bytes`, `with_raw_frames()`, `with_duration(Duration)` (a length at `fps`; adapters round up to a count they make) and `with_loop(Duration)` (cross-fade that much of the end into the start and drop it, so the clip loops seamlessly; the length is after the cross-fade). `plan()` returns the `ClipPlan` (`keep`, `crossfade`, `make_at_least`, `strict`, `result_frames(made)`); `crossfade_loop(&frames, n)` is the blend, public for your own frames. `validate()` checks only what every adapter shares: sizes, frames and `max_bytes` above zero, `fps` in range, and the duration and loop (`Invalid("duration")`, `Invalid("loop")`: zero, under half a frame, or over half the frames made). `GeneratedClip::duration()` is `frames / fps`. A `GeneratedClip` carries the MP4 bytes, `content_type` (`video/mp4`), `frames`, `fps`, `width`, `height`, `seed` and, when asked, `raw_frames` (RGB8). `DynVideoGenerator` is the cloneable handle and an `mbr_health::HealthCheck` named `videogen`; it is `Down` with the error code.

`VideoError::code()` is one of `generator_unreachable`, `workflow_refused` (`Refused`, a picture refused in a scene), `out_of_memory`, `bad_output`, `cancelled`, `timeout` or `other`, the same strings as `mbr_imagegen::GenerateError::code()`. `InvalidFrames { requested, below, above }` names the nearest valid counts (plain frame counts only). `TooLong { max_frames }` (`other`): the planned frames exceed the adapter's limit, before any work. `Display` and `Debug` never carry the description, the negative description or the picture.

Spans: `videogen.generate` (`videogen.adapter`, `videogen.width`, `videogen.height`, `videogen.frames`, `videogen.image`, `videogen.seed`, `videogen.bytes`, `outcome`) and `videogen.health`; `videogen.scene` (`videogen.candidates`, `videogen.chosen`, `videogen.frames`, `videogen.seed`, `outcome`; never a description). The crate initialises no subscriber.

## When not to use
- Do not use it for hosted video APIs or other models without writing an adapter; implement `VideoGenerator` and run `testkit` against it.
- Do not expect clips longer than 97 frames from `local` unless built with `long_clips()` (265 frames, about 11 s, at 768 × 512 only on 24 GB).
- Do not expect keyframe (end-frame) conditioning, audio, video upscaling, frame interpolation or multi-shot sequences.
- Do not expect it to queue jobs or store clips; the consumer does both.

## Features
- `mem`: `MemVideoGenerator::new()` returns `MemVideoGenerator::MP4`, a real 9-frame 64 × 64 H.264 MP4, and reports the request's frames, size, fps and seed (or `DEFAULT_SEED`, 0). Switches: `delay(Duration)` (honours cancel), `fail_with(fn() -> VideoError)`, `unhealthy()`. `max_frames(n)` refuses longer plans with `TooLong`. `calls()` counts started runs and `requests()` returns every request that started a run, across clones. A duration or loop is honoured: `frames` is the plan's `keep`-or-more after the cross-fade.
- `testkit`: `conformance(make)`, `run_happy_path` (includes `loops_to_length`: 1 s with a 0.25 s loop returns at least 1 s; a zero loop is `Invalid("loop")`), `cancels_promptly` (within 100 ms), `fails_with(code)`, `health_is_up`, `health_is_down` and the individual checks.
- `local`: `local::encode_mp4(&[RgbFrame], fps, bitrate, max_bytes)` encodes RGB8 frames as a fast-start H.264 MP4 (High profile, 4:2:0) in pure Rust; `bitrate` 0 means `default_bitrate(w, h)` (0.3 × w × h × 24 b/s). The same frames give the same bytes.
- `local`: `LocalVideoGenerator::builder(model_dir)` with `steps` (7), `max_pixels` (768 × 512), `max_frames` (97), `encoding_cache` (32), `bitrate`, `device`, `gpu_lock(GpuLock)`, `long_clips()` (`max_frames(265)`), then `build(cancel)`, which returns `LoadError` naming the missing or broken part. The model directory holds `ltxv-2b-0.9.8-distilled.safetensors` and, at the top or under `text_encoder_gguf/`, `t5-v1_1-xxl-encoder-Q5_K_M.gguf` and `tokenizer.json`. Sides are multiples of 32 (at least 256) within `max_pixels`, else `Invalid("size")`; frames are `8k + 1` within `max_frames`, else `InvalidFrames`; with a duration or loop the count is rounded up to `8k + 1` and the loop is cross-faded after decode, before the one encode (raw frames are the looped ones); over `max_frames` is `TooLong`. A picture is centre-cropped and resized; under 256 px on its short side is `Invalid("input picture")`. One job at a time (`Busy`); a cancel stops the GPU at the next step or decode tile. The same request and seed give the same bytes. `fps` only re-times the file; the model moves at 24 fps. `release()` frees the GPU models and keeps T5 (CPU) and its encoding cache. Events: `videogen.step` (debug, `step`, `steps`, `ms`), `videogen.local.phase` (debug, `phase`, `ms`), span `videogen.local.load`.
- `local-cuda`, `local-flash-attn`: `local` on an NVIDIA GPU, with fused attention. About 13 s and 17 GB for 97 frames at 768 × 512 on an RTX 3090 Ti; a new description adds about 9 s of T5 on the CPU (about 12 s near the 128-token limit). With `mbr-imagegen` on one 24 GB GPU, share a `GpuLock::new(Residency::Exclusive).with_wait(..)`. Guide: `docs/guides/videogen-local.md` (licence: LTXV Open Weights License 0.X, $10M revenue threshold, use restrictions passed on to users).

- `compose`: `Scene::new(motion)` with `picture_prompt`, `picture(Bytes)` (skip making one), `negative_prompt` (both generators), `size` (768 × 512), `picture_size` (default clip × 1.5 in multiples of 16, longest side ≤ 1280: 1152 × 768), `duration` (4 s), `looping()` (1 s) or `crossfade(d)`, `fps` (24), `candidates(1..=8)`, `choose(Fn(&[GeneratedImage]) -> usize)` (default first; out of range is `Invalid("chosen candidate")`), `seed` (candidate i uses seed + i, the clip seed), `raw_frames()`, `on_progress(Fn(SceneProgress))` (`Picture { index, of }`, `Chosen { index }`, `Animating`, `Done`). `render(&images, &videos, cancel)` or `render_video(&videos, cancel)` (`Invalid("picture generator")` if a picture must be made) returns `SceneClip { clip, picture, candidates, chosen, seed }`. Request errors are refused before any picture; image errors keep their codes (`From<GenerateError> for VideoError`); a cancel stops either phase. On an RTX 3090 Ti with a shared Exclusive `GpuLock`, see the guide for timings.

## Environment
None at run time. The crate's own GPU tests read `MBR_VIDEOGEN_MODEL_DIR`.

## Wiring example
```rust,no_run
use mbr_videogen::{CancellationToken, DynVideoGenerator, VideoGenerator, VideoRequest};

async fn run_one(generator: &DynVideoGenerator, job_id: &str, prompt: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    generator.health().await?; // or register generator.clone() with mbr-health
    let cancel = CancellationToken::new(); // keep a clone to stop this job
    let request = VideoRequest::new(prompt, 768, 512, 97, 32 << 20).with_run_label(job_id);
    let clip = generator.generate(request, cancel).await?; // Err(e) => report e.code()
    Ok(clip.bytes.to_vec())
}
```

## Test adapter
`MemVideoGenerator` (feature `mem`) needs no GPU: `MemVideoGenerator::new().delay(Duration::from_secs(60))` lets you test cancellation on `#[tokio::test(start_paused = true)]`, and `.fail_with(|| VideoError::Busy)` tests a failure path. For your own adapter, run `testkit::conformance(|| adapter.clone())` and the targeted checks (feature `testkit`).
