# mbr-ffmpeg

Contained ffmpeg and ffprobe for user uploads: probe a clip, refuse what doesn't fit, plan an H.264 ladder, a poster and still-image renditions, and run them with no shell, bounded output, hard timeouts and a kill on drop.

```toml
[dependencies]
mbr-ffmpeg = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.2.0" }
```

Guide: [`docs/guides/media.md`](../../docs/guides/media.md).

## A clip

```rust,no_run
use std::path::{Path, PathBuf};

use mbr_ffmpeg::{Encoding, Ffmpeg, Limits, plan, probe};

async fn clip(input: &Path, out: &Path) -> mbr_ffmpeg::Result<()> {
    let ff = Ffmpeg::default();                       // ffmpeg and ffprobe from PATH
    let limits = Limits::default();                   // 90 s (+250 ms), ladder 1080/720/480
    let media = probe::classify(ff.probe(input).await?, &limits)?; // too_long, unreadable, unsupported_format
    let ladder = plan::ladder(&media, &limits, &Encoding::default());
    let done = ff.transcode(&ladder, input, out).await?;            // 1080p.mp4, 720p.mp4, ...
    let files: Vec<PathBuf> = done.outputs.iter().map(|(_, p)| p.clone()).collect();
    ff.verify_outputs(&media, &files).await?;                       // every output >= 97% of the probe
    ff.poster(&plan::poster(&media, &limits, &Encoding::default()), input, out).await?;
    Ok(())
}
```

- Outputs are H.264 High, yuv420p, AAC (when the source has sound), `+faststart`, upright with no display matrix, and carry no metadata: location, make and model are dropped.
- HDR (PQ or HLG) is tone-mapped to SDR once, before the split. Frame rate is capped at 30 above 31 fps. Sources are never upscaled.

## A still

```rust,no_run
use std::path::Path;

use mbr_ffmpeg::{Crop, Encoding, Ffmpeg, ImageSpec, Size, plan};

async fn still(photo: &Path, out: &Path) -> mbr_ffmpeg::Result<()> {
    let ff = Ffmpeg::default();
    let size = ff.still_size(photo).await?;
    let spec = ImageSpec::avatar();                   // or banner(), or your own:
    let _thumbs = ImageSpec::new([("640x360", Size::new(640, 360))], Size::new(640, 360));
    if spec.fits(size) {
        let p = plan::image(&spec, size, Crop::FULL, &Encoding::default());
        ff.image(&p, photo, out).await?;              // out/512.webp, out/128.webp
    }
    Ok(())
}
```

Every rendition is WebP with no EXIF, XMP or GPS. The crop is clamped to the picture and trimmed about its centre to the first rendition's aspect ratio.

## Failures

`Failure { code, detail }`. `FailureCode` serialises snake_case: `too_long`, `unreadable`, `unsupported_format` (the file's fault, not retryable) and `processing_failed`, `original_missing`, `timeout`, `tool_unavailable` (`retryable()`). `code.message()` is safe to show the uploader; `detail` is for logs.
