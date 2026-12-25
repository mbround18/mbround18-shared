//! The film step: clips cut together, with what happens to each, and the sound put on.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use mbr_ffmpeg::plan::{self, Cut, Line, Size, Soundtrack};
use mbr_ffmpeg::{Encoding, Failure, FailureCode, Ffmpeg};
use mbr_storyboard::{Entry, Moment};

use crate::pipeline::{Edit, Spoken};
use crate::sounds;
use crate::steps::{Made, blocking};
use crate::title;

/// How long a shot runs before its line starts, and after it ends.
const LEAD_MS: u32 = 300;
const TAIL_MS: u32 = 400;
/// How far into its shot a blow lands: long enough to see it coming.
const HIT_MS: u32 = 600;
/// Slow motion's speed, as a percentage.
const SLOW: u32 = 50;

fn unjoined(e: &Failure) -> String {
    if e.code == FailureCode::ToolUnavailable {
        "Joining clips needs ffmpeg. Install it (`sudo apt install ffmpeg`) and run this again."
            .to_owned()
    } else {
        format!("The film can't be put together: {}", e.detail)
    }
}

/// How a clip of `length_ms` is shown.
const fn shown(length_ms: u32, edit: Option<&Edit>) -> Cut {
    let mut cut = Cut::new(length_ms);
    let Some(edit) = edit else { return cut };
    match edit.moment {
        Moment::None => {}
        Moment::Hit => cut.hit_ms = Some(HIT_MS),
        Moment::Slow => cut.speed = SLOW,
    }
    cut.entry = match edit.entry {
        Entry::Cut => plan::Entry::Cut,
        Entry::Dissolve => plan::Entry::Dissolve,
        Entry::Black => plan::Entry::Black,
    };
    cut
}

/// The title over a clip, drawn into the run's folder.
async fn words(edit: Option<&Edit>, size: Size, to: PathBuf) -> Result<Option<PathBuf>, String> {
    let Some(edit) = edit.filter(|e| !e.title.trim().is_empty()) else {
        return Ok(None);
    };
    let title = edit.title.trim().to_owned();
    let now = jiff::Timestamp::now();
    let png = blocking(move || title::render(&title, size, now)).await?;
    let png = png.map_err(|e| format!("The title can't be drawn: {e}"))?;
    tokio::fs::write(&to, png)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(to))
}

/// Cuts the clips together at the first one's size, and puts the sound on. A clip shorter than
/// its line holds its last frame until the line is over.
pub(crate) async fn film(
    id: &str,
    clips: &[String],
    (music, lines): (Option<&str>, &[Spoken]),
    edits: &[Edit],
    dir: &Path,
) -> Result<Made, String> {
    let ffmpeg = Ffmpeg::default();
    let mut paths = Vec::new();
    let mut cuts = Vec::new();
    let mut titles = Vec::new();
    let mut spoken = Vec::new();
    let mut size = None;
    for (i, clip) in clips.iter().enumerate() {
        let path = dir.join(format!("{clip}.mp4"));
        let clip_is = ffmpeg.measure(&path).await.map_err(|e| unjoined(&e))?;
        let size = *size.get_or_insert_with(|| Size::new(clip_is.width, clip_is.height));
        let edit = edits.iter().find(|e| e.clip == *clip);
        let mut cut = shown(clip_is.duration_ms, edit);
        cut.title = words(edit, size, dir.join(format!("{id}.title{i}.png"))).await?;
        titles.extend(cut.title.clone());
        if let Some(line) = lines.iter().find(|l| l.clip == *clip) {
            let said = recording(dir, &line.voice).await?;
            let needs =
                LEAD_MS + TAIL_MS + ffmpeg.sound_length(&said).await.map_err(|e| unjoined(&e))?;
            cut.hold_ms = needs.saturating_sub(cut.shown_ms());
            spoken.push((i, said));
        }
        cuts.push(cut);
        paths.push(path);
    }
    let size = size.ok_or("choose at least one clip")?;
    let join = plan::join(size, 24, &Encoding::default(), cuts);
    let starts = join.starts_ms();
    let hits = join.cuts.iter().zip(&starts);
    let sound = Soundtrack {
        music: match music {
            Some(id) => Some(recording(dir, id).await?),
            None => None,
        },
        lines: spoken
            .into_iter()
            .map(|(i, path)| Line {
                path,
                at_ms: starts[i] + LEAD_MS,
            })
            .collect(),
        hits: hits
            .filter_map(|(cut, start)| Some(start + cut.hit_ms?))
            .collect(),
    };
    let silent = dir.join(format!("{id}.silent.mp4"));
    let joined = ffmpeg.join(&join, &paths, &silent).await;
    for title in titles {
        let _ = tokio::fs::remove_file(title).await;
    }
    joined.map_err(|e| unjoined(&e))?;
    if sound.is_empty() {
        return Ok(Made::one("mp4", take(&silent).await?, None));
    }
    let length = ffmpeg
        .measure(&silent)
        .await
        .map_err(|e| unjoined(&e))?
        .duration_ms;
    let whole = dir.join(format!("{id}.part.mp4"));
    let mixed = ffmpeg
        .mix(&plan::mix(length), &silent, &sound, &whole)
        .await;
    let _ = tokio::fs::remove_file(&silent).await;
    mixed.map_err(|e| unjoined(&e))?;
    Ok(Made::one("mp4", take(&whole).await?, None))
}

/// Reads a file that is written again under its own name; one left over does no harm.
async fn take(path: &Path) -> Result<Bytes, String> {
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_file(path).await;
    Ok(bytes.into())
}

/// The music or speech the step `id` made.
async fn recording(dir: &Path, id: &str) -> Result<PathBuf, String> {
    for extension in sounds::extensions() {
        let path = dir.join(format!("{id}.{extension}"));
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Ok(path);
        }
    }
    Err(format!("the sound from “{id}” is missing"))
}
