## Purpose
Contained ffprobe and ffmpeg for untrusted uploads. Pure modules turn ffprobe JSON and `Limits` into decisions and argument vectors; `Ffmpeg` runs them.
- `types`: `Limits` (camelCase serde, `allowed_duration_ms`), `Probe` (camelCase facts out), `FailureCode` (snake_case, `#[non_exhaustive]`, `retryable`, `as_str`, `message`), `Failure { code, detail }` (thiserror), `Result<T>`.
- `probe`: `args(path)`, `parse(json) -> Source`, `classify(Source, &Limits) -> Media` (refusals in order: unreadable container, no video stream, codec off `CODECS`, too long), `check_duration`. `Media::probe()` gives the `Probe`. Rotation comes from the display matrix or the `rotate` tag; quarter turns swap width and height.
- `plan`: `ladder(&Media, &Limits, &Encoding) -> LadderPlan` (one ffmpeg run, `split` graph, rungs at or under the source, never upscaled, even sides, H.264 High with per-step CRF/maxrate, HDR tone-mapped once, fps capped at 30 above 31), `poster` (720 short side, JPEG, seek points 1 s, 25 %, 50 %), `image(&ImageSpec, Size, Crop, &Encoding) -> ImagePlan` (crop clamped and trimmed to the first rendition's aspect, WebP renditions), `fit`, `seek_points`. `ImageSpec { renditions: Vec<(String, Size)>, minimum }` with `avatar()` (512, 128; min 256x256), `banner()` (1500x500, 750x250; min 1200x400), `new`, `fits`.
- `plan::join(Size, fps, &Encoding, Vec<Cut>) -> JoinPlan` and `Ffmpeg::join(&plan, &clips, output)`: clips of any shape cut together in order into one silent H.264 MP4 (fitted on black, one frame rate). `Cut::new(length_ms)` shows a clip as it is; its public fields add `speed` (25 to 100 percent), `hold_ms` (last frame), `hit_ms` (flash and shake), `title` (transparent PNG over the frame) `entry: Entry::{Cut, Dissolve, Black, Whip}` and `camera: Camera::{Still, PushIn, PullOut, PanLeft, PanRight, TiltUp, TiltDown}` (a slow move over the whole clip). Entries never change timing; `JoinPlan::starts_ms()` says when each clip starts, then the film's length.
- `plan::mix(length_ms) -> MixPlan` and `Ffmpeg::mix(&plan, film, &Soundtrack { music, lines: Vec<Line { path, at_ms }>, hits: Vec<ms>, ambience: Vec<Ambience { bed: Bed::{Rain, Wind, Fire, Engine, Hum}, from_ms, to_ms }>, effects: Vec<Cue { effect: Effect::{Click, Whoosh, Engine, Beep, Thunder}, at_ms }> }, output)`: music repeated or cut to length, evened to -20 LUFS and faded at both ends, lines at -16 LUFS on top with the music ducked under them, a synthesised boom at each hit; ambience (ducked with the music) and effects are synthesised by ffmpeg too; the picture is copied. `Ffmpeg::decode_sound(path, rate, longest) -> Vec<f32>` gives mono samples of up to `longest`. `Ffmpeg::sound_length(path) -> ms` vets an uploaded recording: only `SOUND_CONTAINERS` are opened, never playlists.
- `location`: `args`, `parse -> Recorded::{Nothing, Point { lat, lng }, Malformed}` and `iso6709` (decimal-degree ISO 6709 only). Nothing logs the point.
- `run`: `Ffmpeg { ffmpeg, ffprobe, timeouts }` (`Default` = PATH names; `new`) with `version`, `probe`, `recorded_point`, `transcode`, `poster`, `still_size`, `image`, `measure`, `verify_outputs`; free `check_complete` and `parse_version`. Every run: argument vector (no shell), stdin closed, stdout and stderr drained concurrently into capped buffers (4 MiB / 64 KiB), killed on drop, killed past `Timeouts::ffmpeg` (10 min) or `ffprobe` (1 min) and, for the ladder, when `out_time` stalls for `stall` (60 s): `FailureCode::Timeout`. A binary that cannot be started is `ToolUnavailable`. Each run is a `tracing` span `ffmpeg.run` with `operation`, `program`, `outcome` (`ok`, `exit_nonzero` or a failure code) and `duration_ms`.

## When not to use
- Do not hand it a shell string or user-chosen arguments: plans build every argument, and the only inputs are paths and numbers.
- Do not use it for live streaming, HLS/DASH packaging or long-form video; it is shaped for short clips (default ceiling 90 s) processed in one run.
- Do not run it on the request path of a web handler; a transcode takes seconds to minutes. Run it from a worker fed by a queue (NATS JetStream).
- Do not treat `Failure::detail` as user-facing; show `FailureCode::message()`.
- Do not store `location::Recorded` points; turn them into whatever the caller needs (a distance) and drop them.

## Features
- `integration`: builds the real-ffmpeg tests (`tests/transcode.rs`, `tests/refuse.rs`). They generate inputs with `lavfi` and skip with a message when ffmpeg or ffprobe is not on `PATH`.

## Environment
None. Binaries come from `PATH` (`Ffmpeg::default()`) or the paths given to `Ffmpeg::new`; read them from your own config if they live elsewhere. Needs ffmpeg 5.1 or newer with libx264, aac and libwebp.

## Wiring example
```rust,no_run
use std::{path::{Path, PathBuf}, time::Duration};
use mbr_ffmpeg::{Crop, Encoding, Failure, Ffmpeg, ImageSpec, Limits, Timeouts, plan, probe};

async fn demo(input: &Path, photo: &Path, out: &Path) -> Result<(), Failure> {
    let ff = Ffmpeg::new("/usr/bin/ffmpeg", "/usr/bin/ffprobe", Timeouts {
        ffmpeg: Duration::from_secs(300),                  // whole transcode
        ffprobe: Duration::from_secs(30),
        stall: Duration::from_secs(60),                    // out_time standing still
    });
    ff.version().await?;                                   // ToolUnavailable at startup, not mid-job
    let limits = Limits::default();
    let encoding = Encoding { preset: "faster".into(), threads: Some(4) };
    // A refusal (!f.code.retryable()) goes back to the uploader as f.code.message();
    // anything retryable is redelivered later.
    let media = probe::classify(ff.probe(input).await?, &limits)?;
    let ladder = ff.transcode(&plan::ladder(&media, &limits, &encoding), input, out).await?;
    let files: Vec<PathBuf> = ladder.outputs.iter().map(|(_, p)| p.clone()).collect();
    let _measured = ff.verify_outputs(&media, &files).await?;
    let _poster = ff.poster(&plan::poster(&media, &limits, &encoding), input, out).await?;
    let _probe = media.probe();                            // serialise for the record

    let size = ff.still_size(photo).await?;
    let spec = ImageSpec::banner();
    if spec.fits(size) {
        let crop = Crop { x: 0.0, y: 0.1, w: 1.0, h: 0.5 };
        if crop.is_valid() {
            ff.image(&plan::image(&spec, size, crop, &encoding), photo, out).await?;
        }
    }
    Ok(())
}
```

## Test adapter
None needed: `probe::parse`, `probe::classify`, every `plan::*` and `location::*` are pure and take captured ffprobe JSON (see `tests/fixtures/probe/`, from ffprobe 5.1 and 6.1). For runs, point `Ffmpeg::new` at a missing path to exercise `ToolUnavailable`.
