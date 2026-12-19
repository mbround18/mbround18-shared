# Research: spec 024

All decisions are grounded in the 2026-12-19 tavern run: `crates/mbr-videogen/examples/zz_tavern.rs`, an uncommitted throwaway program that this spec replaces.

## R1. How a duration becomes a frame count

- **Decision.** The port knows only "at least N frames"; each adapter applies its own frame rule.
  - `VideoRequest::plan()` returns a `ClipPlan { keep, crossfade, make_at_least }`:
    - `keep` is `ceil(duration × fps)`, or `frames` when there is no duration.
    - `crossfade` is `round(loop × fps)`, at least 1, or 0 without a loop.
    - `make_at_least` is `keep + crossfade`.
  - `local` rounds `make_at_least` up to the next `8k + 1`. `mem` uses it as is.
  - The result keeps `made − crossfade` frames, at least `keep`.
- **Rationale.** The `8k + 1` rule belongs to LTX, not to the port. Rounding up keeps the promise "at least this long" (FR-001), and the tavern case comes out exactly: 241 + 24 = 265 = 8·33 + 1.
- **Backward compatibility.** A request with an explicit `frames` and no duration or loop keeps today's strict rule: `InvalidFrames` with the two nearest counts (SC-006). Rounding applies only when a duration or a loop is set.
- **Alternatives considered.**
  - Expose the frame rule through `describe()`. That adds a port method for one adapter's quirk.
  - Make the caller round. That is the glue this spec removes.

## R2. The loop blend

- **Decision.** A core function, `crossfade_loop(frames, crossfade) -> Vec<Vec<u8>>`, in a pure module with no new dependencies.
  - Result frame `i < N` is `round(src[i]·w + src[n−N+i]·(1−w))`, with `w = (i+1)/(N+1)`. The last N source frames are dropped.
  - It uses `f32::mul_add`, so the output is deterministic on any target.
- **Rationale.** This is what the tavern run did, and it looked seamless.
  - In the order the frames play, the last kept frame `src[n−N−1]` is followed by result frame 0. That frame is about `src[n−N]` (w = 1/(N+1)), so the motion continues.
  - The blend ends on `src[N−1]` at almost full weight, which then runs into `src[N]`.
- **Alternatives considered.**
  - Ping-pong (forward, then reversed). Reversed sipping looks wrong.
  - End-frame conditioning. It is out of scope and not in the port.

## R3. Where the blend runs

- **Decision.** Each adapter applies the loop after decoding and before encoding, so the clip is encoded once and `raw_frames` returns the looped frames.
  - `local` calls `crossfade_loop` in `pipeline.rs`.
  - `mem` has a fixed MP4 and only reports the planned shape.
- **Rationale.** Re-encoding a decoded MP4 costs quality and time, and the conformance suite can check the shape of any adapter.

## R4. Long clips

- **Decision.** `LocalVideoGeneratorBuilder::long_clips()` sets `max_frames(265)` and keeps `max_pixels` at 768 × 512.
- **Rationale.** These sizes were measured, and the numbers are recorded in `specs/023-videogen-ltx/test-ledger.md` and the tavern run:
  - 265 frames at 768 × 512 for image→video ran in 56 s.
  - 257 frames for prompt→video fit.
  - 257 frames at 1216 × 704 was `OutOfMemory`.
- **New error.** A request over the limit gets `VideoError::TooLong { max_frames }` before any work. A duration is not an "invalid frame count", so it gets its own error.

## R5. The Scene's shape

- **Decision.** `Scene` is a builder whose `render` is generic over the two ports:

  ```rust
  async fn render<I: ImageGenerator, V: VideoGenerator>(&self, images: &I, videos: &V, cancel) -> Result<SceneClip, VideoError>
  ```

  `render_video(&V, cancel)` is for scenes with no scene description, or with a picture supplied by the caller.
- **The picture.** Its size defaults to the clip size × 1.5, rounded to a multiple of 16 and capped at 1280 on the longer side, keeping the aspect: 768 × 512 gives 1152 × 768. `picture_size(w, h)` overrides it.
- **Seeds.** The scene seed is `S`, or a random one reported back. Candidate `i` uses `S + i`, and the video uses `S`.
- **The chooser.** `choose(Fn(&[GeneratedImage]) -> usize)`. It is synchronous, because an interactive chooser can render the candidates first and then build the scene with `picture(bytes)`.
- **Rationale.** The ports use `impl Future`, which is not object-safe, so generics are the natural shape.
- **Alternatives considered.**
  - `&dyn ImageGeneratorDyn` and `DynVideoGenerator`. Callers can pass those too, because both implement the ports.
  - An async chooser. More complex, and nothing needs it yet.

## R6. Dependencies for `compose`

- **Decision.** Change the manifest:
  - `mbr-imagegen = { path, version, optional = true }`, with no features.
  - `local` enables `"dep:mbr-imagegen", "mbr-imagegen/local"`.
  - `compose = ["dep:mbr-imagegen"]`.
- **Rationale.** `compose` must not pull in candle (constitution I and II). `check-features` builds each feature on its own, which proves it.

## R7. Errors and progress

- **Errors.** `From<GenerateError> for VideoError` keeps the codes. Two variants are added to `VideoError`:
  - `Refused(String)`, with code `workflow_refused`, matching `mbr-imagegen`;
  - `TooLong { max_frames }`, with code `other`.
- **Progress.** `on_progress(Fn(SceneProgress))`, with `SceneProgress::Picture { index, of }`, `Chosen { index }`, `Animating` and `Done`.
  - Looping and encoding happen inside the video adapter, so the scene cannot see them separately. They are part of `Animating`.
  - Spec US4 scenario 1 is updated to match (see "as built" in the plan when implemented).
- **Cancellation.** The scene passes its token to each generator call and checks it between phases. So a cancel ends the scene as fast as the generator in use stops (SC-004).
