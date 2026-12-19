# Data model: spec 024

## VideoRequest: new options (core)

| Field | Type | Default | Rule |
|---|---|---|---|
| `duration` | `Option<Duration>` | `None` | `> 0`, else `Invalid("duration")`. When set, it replaces `frames` as the length. |
| `crossfade` | `Option<Duration>` | `None` | `> 0`, else `Invalid("loop")`. `round(crossfade × fps)` must be ≥ 1 and at most half the frames made, else `Invalid("loop")`. |

There are two builders:
- `with_duration(d)` also sets `frames` to `ceil(d × fps)`, so adapters that read `frames` still see a sensible value.
- `with_loop(crossfade)` turns on looping.

## ClipPlan (core, from `VideoRequest::plan()`)

| Field | Meaning |
|---|---|
| `keep` | Frames the result must have at least: `ceil(duration × fps)`, or `frames`. |
| `crossfade` | Frames blended and dropped: `round(crossfade × fps)`, or 0. |
| `make_at_least` | `keep + crossfade`. An adapter rounds it up to its own frame rule. |
| `strict` | `true` when neither a duration nor a loop is set. The adapter then uses `frames` exactly, as before. |

An adapter makes `made ≥ make_at_least` frames and returns `made − crossfade` of them. For the tavern: keep 240, crossfade 24, make 264 → 265 (8k+1), result 241 frames = 10.04 s.

## GeneratedClip: additions

- `duration() -> Duration` = `frames / fps`.
- `frames`, and `raw_frames` when asked for, describe the result after the loop.

## VideoError: additions

| Variant | Code | When |
|---|---|---|
| `Refused(String)` | `workflow_refused` | The image generator refused, passed through by a scene. |
| `TooLong { max_frames }` | `other` | The planned frames exceed the adapter's maximum. Reported before any work. |

## Scene (feature `compose`)

| Field | Default | Notes |
|---|---|---|
| `motion` | required | The motion description, for the video generator. |
| `picture_prompt` | `None` | The scene description for the first frame. Without it, and without `picture`, the scene is prompt→video. |
| `picture` | `None` | A picture supplied by the caller. It replaces the picture phase. |
| `negative_prompt` | empty | Passed to both generators. |
| `width`, `height` | 768 × 512 | The clip size. |
| `picture_size` | clip × 1.5, multiple of 16, longest side ≤ 1280 | The first frame's size, same aspect as the clip. |
| `duration` | 4 s | |
| `crossfade` | `None`; `looping()` sets 1 s | |
| `fps` | 24 | |
| `candidates` | 1 | 1 to 8. |
| `chooser` | first | `Fn(&[GeneratedImage]) -> usize`. An index out of range gives `Invalid("chosen candidate")`. |
| `seed` | random | Candidate `i` uses `seed + i`; the video uses `seed`. |
| `max_bytes` | 64 MiB for the clip, 32 MiB per picture | |
| `on_progress` | none | `Fn(SceneProgress)` |

## SceneProgress

`Picture { index, of }` (1-based) → `Chosen { index }` → `Animating` → `Done`. A scene with no picture phase reports only `Animating` and `Done`.

## SceneClip (result)

| Field | |
|---|---|
| `clip` | the `GeneratedClip` |
| `picture` | `Option<Bytes>`: the picture animated, made or supplied |
| `candidates` | `Vec<GeneratedImage>`: every candidate made, in order |
| `chosen` | `Option<usize>` |
| `seed` | the scene seed |
