//! The film step: clips cut together, with what happens to each, and the sound put on.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use mbr_ffmpeg::plan::{self, Cue, Cut, Line, Size, Soundtrack};
use mbr_ffmpeg::{Encoding, Failure, FailureCode, Ffmpeg};
use mbr_storyboard::{Ambience, Camera, Effect, Entry, Moment};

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
        Entry::Whip => plan::Entry::Whip,
    };
    cut.camera = match edit.camera {
        Camera::Still => plan::Camera::Still,
        Camera::PushIn => plan::Camera::PushIn,
        Camera::PullOut => plan::Camera::PullOut,
        Camera::PanLeft => plan::Camera::PanLeft,
        Camera::PanRight => plan::Camera::PanRight,
        Camera::TiltUp => plan::Camera::TiltUp,
        Camera::TiltDown => plan::Camera::TiltDown,
    };
    cut
}

/// The background sound of each scene, on without a break while it stays the same. `edits` has one
/// for each clip, and `starts` the film's end after the last clip's start.
fn beds(edits: &[Option<&Edit>], starts: &[u32]) -> Vec<plan::Ambience> {
    let mut beds: Vec<plan::Ambience> = Vec::new();
    for (edit, at) in edits.iter().zip(starts.windows(2)) {
        let bed = match edit.map_or_default(|e| e.ambience) {
            Ambience::None => continue,
            Ambience::Rain => plan::Bed::Rain,
            Ambience::Wind => plan::Bed::Wind,
            Ambience::Fire => plan::Bed::Fire,
            Ambience::Engine => plan::Bed::Engine,
            Ambience::Hum => plan::Bed::Hum,
        };
        match beds.last_mut() {
            Some(last) if last.bed == bed && last.to_ms == at[0] => last.to_ms = at[1],
            _ => beds.push(plan::Ambience {
                bed,
                from_ms: at[0],
                to_ms: at[1],
            }),
        }
    }
    beds
}

/// What is heard as each clip starts. A whip-pan can be heard even when nothing was chosen.
fn cues(edits: &[Option<&Edit>], starts: &[u32]) -> Vec<Cue> {
    let heard = edits.iter().zip(starts).filter_map(|(edit, &at_ms)| {
        let edit = edit.as_ref()?;
        let effect = match edit.effect {
            Effect::None if edit.entry == Entry::Whip => plan::Effect::Whoosh,
            Effect::None => return None,
            Effect::Click => plan::Effect::Click,
            Effect::Whoosh => plan::Effect::Whoosh,
            Effect::Engine => plan::Effect::Engine,
            Effect::Beep => plan::Effect::Beep,
            Effect::Thunder => plan::Effect::Thunder,
        };
        Some(Cue { effect, at_ms })
    });
    heard.collect()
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
    let edits: Vec<_> = clips
        .iter()
        .map(|clip| edits.iter().find(|e| e.clip == *clip))
        .collect();
    for (i, clip) in clips.iter().enumerate() {
        let path = dir.join(format!("{clip}.mp4"));
        let clip_is = ffmpeg.measure(&path).await.map_err(|e| unjoined(&e))?;
        let size = *size.get_or_insert_with(|| Size::new(clip_is.width, clip_is.height));
        let edit = edits[i];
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
        ambience: beds(&edits, &starts),
        effects: cues(&edits, &starts),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(ambience: Ambience, entry: Entry, effect: Effect) -> Edit {
        Edit {
            clip: String::new(),
            moment: Moment::None,
            entry,
            title: String::new(),
            camera: Camera::PushIn,
            effect,
            ambience,
        }
    }

    #[test]
    fn a_scenes_sound_goes_on_across_its_cuts() {
        let rain = edit(Ambience::Rain, Entry::Whip, Effect::None);
        let hum = edit(Ambience::Hum, Entry::Whip, Effect::Click);
        let edits = [Some(&rain), Some(&rain), None, Some(&rain), Some(&hum)];
        let starts = [0, 10, 20, 30, 40, 50];
        let beds: Vec<_> = beds(&edits, &starts)
            .iter()
            .map(|b| (b.bed, b.from_ms, b.to_ms))
            .collect();
        assert_eq!(
            beds,
            [
                (plan::Bed::Rain, 0, 20),
                (plan::Bed::Rain, 30, 40),
                (plan::Bed::Hum, 40, 50)
            ]
        );
        let cues: Vec<_> = cues(&edits, &starts)
            .iter()
            .map(|c| (c.effect, c.at_ms))
            .collect();
        assert_eq!(cues.len(), 4);
        assert_eq!(cues[1], (plan::Effect::Whoosh, 10));
        assert_eq!(cues[3], (plan::Effect::Click, 40));
    }
}
