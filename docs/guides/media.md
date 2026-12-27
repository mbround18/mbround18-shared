# Media: clips, posters and images

`mbr-ffmpeg` is how an mbround18 service turns an upload into something safe to serve: a
short clip becomes an H.264 ladder and a poster, and a photo becomes a set of WebP
renditions, with nothing of the original's metadata left. This guide is for people wiring
a worker; per-function detail lives in the crate's `llms.md`.

## What it does

| Input | Call | Output |
|---|---|---|
| Any upload | `Ffmpeg::probe` then `probe::classify(source, &limits)` | `Media`, or a refusal: `unreadable`, `unsupported_format`, `too_long` |
| An accepted clip | `plan::ladder` then `Ffmpeg::transcode` | `1080p.mp4`, `720p.mp4`, `480p.mp4` (only steps at or below the source) |
| The ladder's files | `Ffmpeg::verify_outputs` | `Measured` per file; `unreadable` / `decode_incomplete` for a truncated upload |
| An accepted clip | `plan::poster` then `Ffmpeg::poster` | `poster.jpg`, 720 short side, the first bright frame of 1 s, 25 %, 50 % |
| A photo | `Ffmpeg::still_size`, `ImageSpec::fits`, `plan::image`, `Ffmpeg::image` | `<name>.webp` per rendition |
| A clip's recorded place | `Ffmpeg::recorded_point` | `Recorded::Point { lat, lng }`, in memory only |

Every output is upright with no display matrix, carries no location, make, model, EXIF or
XMP, and is never larger than its source. Clips come out as H.264 High, yuv420p, AAC when
the source has sound, with `+faststart`. HDR sources are tone-mapped to SDR.

## Limits

`Limits` is the one knob callers pass. It serialises camelCase, so a job message or a
settings row can carry it unchanged:

```json
{"maxDurationMs":90000,"durationToleranceMs":250,"maxShortSide":1080,"ladder":[1080,720,480],"posterShortSide":720}
```

`Limits::default()` is the table above. A clip is `too_long` past
`maxDurationMs + durationToleranceMs`; ladder steps above `maxShortSide` are dropped.

## Image specs

`ImageSpec { renditions, minimum }` names each rendition and its size, largest first. Every
rendition takes the first one's aspect ratio: `plan::image` clamps the person's crop to the
picture and trims it about its centre to that ratio, so a sloppy crop from a browser still
gives exactly the planned sizes.

| Preset | Renditions | Smallest source |
|---|---|---|
| `ImageSpec::avatar()` | `512` (512x512), `128` (128x128) | 256x256 |
| `ImageSpec::banner()` | `1500x500`, `750x250` | 1200x400 |

Build your own with `ImageSpec::new([("640x360", Size::new(640, 360))], Size::new(640, 360))`.
Check `spec.fits(size)` and `crop.is_valid()` before planning to refuse a bad upload with a
clear reason rather than a stretched result.

## Failures and retries

| Code | Whose fault | `retryable()` | What to do |
|---|---|---|---|
| `too_long`, `unreadable`, `unsupported_format` | the file | no | Tell the uploader `code.message()` and stop |
| `processing_failed` | ffmpeg on a file that probed fine | yes | Redeliver; alert if it repeats |
| `original_missing` | the caller (set it yourself when the upload is gone) | yes | Redeliver |
| `timeout` | the run passed its limit, or the ladder stopped making progress | yes | Redeliver; consider a larger `Timeouts` |
| `tool_unavailable` | ffmpeg or ffprobe can't be started | yes | Fix the image; call `Ffmpeg::version()` at startup so it fails there |

`Failure::detail` is for logs and staff only; it can quote ffmpeg's stderr.

## Cutting clips together

`plan::join(size, fps, &encoding, cuts)` with `Ffmpeg::join(&plan, &clips, output)` cuts
finished clips together in order into one silent H.264 MP4. Clips of another shape or frame
rate are fitted inside the film's. Give it clips you made or already transcoded, not raw
uploads: it doesn't probe or refuse anything.

There is one `Cut` for each clip. `Cut::new(length_ms)` shows the clip as it is, and its fields
change that:

| Field | What it does |
|---|---|
| `speed` | Slow motion: 50 is half speed. The missing frames are worked out from their neighbours |
| `hold_ms` | Keeps the last frame on screen a while longer |
| `hit_ms` | A blow at that moment: a white flash and a dying shake |
| `title` | A PNG with a transparent background, over the whole frame |
| `entry` | `Cut`, `Dissolve` out of the clip before, through `Black`, or a `Whip`-pan |
| `camera` | A slow move over the whole clip: `PushIn`, `PullOut`, `PanLeft`, `PanRight`, `TiltUp`, `TiltDown` |

An entry never moves anything: a dissolve uses the last frame of the clip before, so lines and
hits keep their moments. `plan.starts_ms()` says when each clip starts and how long the film is.

`Ffmpeg::mix(&plan::mix(film_ms), film, &soundtrack, output)` then adds sound without
re-encoding the picture. `Soundtrack` is music, spoken lines with the moment each starts, and
`hits`, each a deep boom made by ffmpeg itself. The music is repeated or cut to fit, faded at
both ends and lowered under speech. `ambience` lays rain, wind, a fire, an engine or a hum under part of the film, and
`effects` puts a click, a whoosh, a rev, beeps or thunder at a moment. ffmpeg makes those too, so
there is no recording to license. `Ffmpeg::sound_length` measures a recording,
and `Ffmpeg::decode_sound` gives its samples.
[Making music and speech](audiogen.md) covers
where the sound can come from.

## Running it safely

- No shell is ever involved: plans build argument vectors, and the only caller inputs are
  paths and numbers.
- stdout and stderr are drained at the same time into capped buffers, so a chatty decoder
  can neither fill memory nor block on a full pipe.
- `Timeouts::default()` is 10 minutes for ffmpeg, 1 minute for ffprobe, and 60 seconds of
  no `out_time` movement for the ladder. Past any of them the process is killed and the
  call returns `timeout`. Dropping the future kills the process too.
- Run it from a worker fed by a queue (NATS JetStream), not from a request handler, and
  ack the message only after the outputs are stored.

## Telemetry

Each process is a `tracing` span `ffmpeg.run` with `operation` (`probe`, `transcode`,
`poster`, `image`, ...), `program`, `outcome` (`ok`, `exit_nonzero`, or a failure code
such as `timeout`) and `duration_ms`. With `mbr-telemetry` installed these become
OpenTelemetry spans under the job's own span, so a slow transcode shows up next to the
message that caused it.

## Deployment

The runtime image needs ffmpeg 5.1 or newer built with libx264, aac and libwebp
(`apt-get install ffmpeg` on Debian bookworm or later is enough). `Ffmpeg::default()` finds
both binaries on `PATH`; `Ffmpeg::new(ffmpeg, ffprobe, timeouts)` takes explicit paths,
which you can read from your own configuration.

## Testing

The pure halves (`probe::parse`, `probe::classify`, `plan::*`, `location::*`) need no
binary: feed them captured ffprobe JSON, as the crate's own `tests/fixtures/probe/` does.
`cargo test -p mbr-ffmpeg --features integration` adds tests that generate inputs with
`lavfi` and run real ffmpeg; they print `skipping: ffmpeg/ffprobe not on PATH` and pass
when the tools are missing.
