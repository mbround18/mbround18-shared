# Contract: mbr-ffmpeg

## Modules

- **`types`**: `FailureCode`, `Limits`, `Probe`, `Failure` (moved out of slam-proto).
- **`probe`**:
  - `args(path)`
  - `parse(json) -> Result<Source, Failure>`
  - `classify(source, &Limits) -> Result<Media, Failure>`
  - `check_duration`
- **`plan`**:
  - `ladder(&Media, &Limits, &Encoding) -> LadderPlan`
  - `poster(..) -> PosterPlan`
  - `image(&ImageSpec, Size, Crop, &Encoding) -> ImagePlan`
  - `fit`
  - `seek_points`
- **`location`**: `parse(json) -> Recorded`, `iso6709`.
- **`run`** (needs tokio `process`):
  - `Ffmpeg::new(ffmpeg_path, ffprobe_path, Timeouts)` provides `version`, `probe`, `recorded_point`, `transcode`, `poster`, `still_size`, `image`, `measure` and `verify_outputs`.
  - `check_complete`

## Rules

- Processes are spawned directly, with no shell. stdout and stderr are drained at the same time and capped.
- When a time limit is hit, the process is killed and the result is `FailureCode::Timeout`.
- If a binary is missing, the result is `FailureCode::ToolUnavailable`.
- Planning functions perform no I/O.
