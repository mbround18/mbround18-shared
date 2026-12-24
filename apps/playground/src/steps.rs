//! Runs one step: reads what it needs from the run's folder and returns the files it made.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use image::{ImageFormat, imageops::FilterType};
use mbr_audiogen::{AudioError, MusicRequest, SpeechRequest};
use mbr_ffmpeg::plan::{Line, Soundtrack};
use mbr_ffmpeg::{Encoding, Failure, FailureCode, Ffmpeg, plan};
use mbr_imagegen::{CancellationToken, GenerateRequest, ImageGenerator};
use mbr_svggen::{
    AuthorGenerator, Message, SvgError, SvgGenerator, SvgRequest, TraceGenerator, TraceOptions,
    VectorImage, trace_picture,
};
use mbr_typst::LogoFormat;
use mbr_videogen::{GeneratedClip, VideoGenerator, VideoRequest};

use crate::board;
use crate::engines::Engines;
use crate::pipeline::{Spoken, Step, StepKind, SvgRoute, expand};
use crate::sounds::{self, Sounds};

const SYSTEM: &str = "You write for a tabletop fantasy game: warm, vivid and specific. Answer \
    with only the text asked for, in plain sentences. No headings, no markdown, no preamble.";
const MAX_IMAGE_BYTES: u64 = 32 << 20;
/// The extension of a clip's last frame.
const LAST_FRAME: &str = "last.png";
const MAX_CLIP_BYTES: u64 = 64 << 20;
/// How long a shot runs before its line starts, and after it ends.
const LEAD_MS: u32 = 300;
const TAIL_MS: u32 = 400;

/// What a step made: files named `<step id>.<extension>`.
#[derive(Debug, Default)]
pub(crate) struct Made {
    /// Extension and contents.
    pub files: Vec<(&'static str, Bytes)>,
    /// The seed used, where there is one.
    pub seed: Option<u64>,
}

impl Made {
    fn one(extension: &'static str, bytes: Bytes, seed: Option<u64>) -> Self {
        Self {
            files: vec![(extension, bytes)],
            seed,
        }
    }

    fn vector(image: VectorImage) -> Self {
        let seed = image.provenance.seed_used;
        let mut files = vec![("svg", Bytes::from(image.svg.into_string()))];
        files.extend(image.preview_png.map(|png| ("png", png)));
        Self { files, seed }
    }
}

/// Where a step finds files.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    /// The run's folder.
    pub dir: &'a Path,
    /// The recordings people have added.
    pub sounds: &'a Sounds,
}

/// Runs `step` in the run's folder; `words` holds the text steps' answers so far.
///
/// # Errors
/// What went wrong, for the person at the page.
pub(crate) async fn run(
    engines: &Engines,
    step: &Step,
    Place { dir, sounds }: Place<'_>,
    words: &HashMap<String, String>,
    cancel: CancellationToken,
) -> Result<Made, String> {
    match &step.kind {
        StepKind::Text { prompt } => {
            let messages = vec![
                Message::system(SYSTEM),
                Message::user(expand(prompt, words)),
            ];
            let answer = engines.text().await?.complete(messages, cancel).await;
            let text = answer.map_err(|e| language(&e))?;
            Ok(Made::one("txt", text.trim().to_owned().into(), None))
        }
        StepKind::Note { words } => Ok(Made::one("txt", words.clone().into(), None)),
        StepKind::Board { idea, shots } => {
            storyboard(engines, &expand(idea, words), *shots, cancel).await
        }
        StepKind::Film {
            clips,
            music,
            lines,
        } => film(&step.id, clips, music.as_deref(), lines, dir).await,
        StepKind::Sound { file, .. } => {
            let (extension, bytes) = sounds.read(file).await?;
            Ok(Made::one(extension, bytes, None))
        }
        StepKind::Music {
            prompt,
            seconds,
            seed,
        } => compose(engines, expand(prompt, words), *seconds, *seed, cancel).await,
        StepKind::Voice { line, voice } => {
            speak(engines, expand(line, words), voice.as_deref(), cancel).await
        }
        StepKind::Image {
            prompt,
            width,
            height,
            seed,
        } => {
            let mut req =
                GenerateRequest::new(expand(prompt, words), *width, *height, MAX_IMAGE_BYTES);
            req.seed = *seed;
            let made = engines.images().await?.generate(req, cancel).await;
            let made = made.map_err(|e| e.to_string())?;
            Ok(Made::one("png", made.bytes, made.seed_used))
        }
        StepKind::Svg {
            route,
            prompt,
            from,
            palette,
        } => {
            let prompt = expand(prompt, words);
            vector(
                engines,
                *route,
                prompt,
                from.as_deref(),
                *palette,
                dir,
                cancel,
            )
            .await
        }
        StepKind::Video {
            prompt,
            from,
            seconds,
            looping,
            tier,
            seed,
        } => {
            let prompt = expand(prompt, words);
            let mut req = clip_request(dir, from.as_deref(), prompt).await?;
            req = req
                .with_duration(Duration::from_secs(u64::from(*seconds)))
                .with_tier((*tier).into())
                .with_raw_frames();
            if *looping {
                req = req.with_loop(Duration::from_secs(1));
            }
            req.seed = *seed;
            animate(engines, req, cancel).await
        }
        StepKind::Card { title, body, from } => {
            card(
                expand(title, words),
                expand(body, words),
                from.as_deref(),
                dir,
            )
            .await
        }
    }
}

async fn card(title: String, body: String, from: Option<&str>, dir: &Path) -> Result<Made, String> {
    let picture = match from {
        Some(from) => Some(match read(dir, from, "svg").await {
            Ok(svg) => (svg.to_vec(), LogoFormat::Svg),
            Err(_) => (read(dir, from, "png").await?.to_vec(), LogoFormat::Png),
        }),
        None => None,
    };
    let now = jiff::Timestamp::now();
    let card = blocking(move || crate::card::render(&title, &body, picture, now)).await?;
    let card = card.map_err(|e| e.to_string())?;
    let mut made = Made::one("pdf", card.pdf.into(), None);
    made.files
        .extend(card.images.into_iter().next().map(|i| ("png", i.into())));
    Ok(made)
}

async fn vector(
    engines: &Engines,
    route: SvgRoute,
    prompt: String,
    from: Option<&str>,
    palette: u16,
    dir: &Path,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let made = match (route, from) {
        (_, Some(from)) => {
            let png = read(dir, from, "png").await?;
            let options = TraceOptions::default().palette(palette);
            blocking(move || trace_boldly(&png, &options)).await?
        }
        (SvgRoute::Trace, None) => {
            let req = SvgRequest::new(prompt, 1024, 1024).with_palette(palette);
            let tracer = TraceGenerator::builder(engines.images().await?).finish();
            tracer.generate(req, cancel).await
        }
        (SvgRoute::Draw, None) => {
            let author = AuthorGenerator::builder(engines.text().await?).finish();
            let made = author
                .generate(SvgRequest::new(prompt, 512, 512), cancel)
                .await;
            return made.map(Made::vector).map_err(|e| language(&e));
        }
    };
    made.map(Made::vector).map_err(|e| e.to_string())
}

async fn compose(
    engines: &Engines,
    prompt: String,
    seconds: u32,
    seed: Option<u64>,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let mut req = MusicRequest::new(prompt, seconds);
    if let Some(seed) = seed {
        req = req.with_seed(seed);
    }
    let made = engines.music().await?.compose(req, cancel).await;
    let made = made.map_err(|e| audio(&e, "composer", "playground-music"))?;
    Ok(Made::one(made.format.extension(), made.bytes, made.seed))
}

async fn speak(
    engines: &Engines,
    text: String,
    voice: Option<&str>,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let mut req = SpeechRequest::new(text);
    if let Some(voice) = voice {
        req = req.with_voice(voice);
    }
    let made = engines.voice().speak(req, cancel).await;
    let made = made.map_err(|e| audio(&e, "narrator", "playground-voice"))?;
    Ok(Made::one(made.format.extension(), made.bytes, None))
}

fn audio(error: &AudioError, who: &str, target: &str) -> String {
    if matches!(error, AudioError::Unreachable) {
        format!("The {who} isn't answering. Start it with `make {target}`.")
    } else {
        error.to_string()
    }
}

async fn storyboard(
    engines: &Engines,
    idea: &str,
    shots: u32,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let model = engines.text().await?;
    let made = board::plan(&*model, idea, shots, cancel).await;
    let board = made.map_err(|e| language(&e))?.ok_or(
        "The language model didn't answer with a storyboard. Try again, or ask for fewer shots.",
    )?;
    let json = serde_json::to_vec_pretty(&board).map_err(|e| e.to_string())?;
    Ok(Made::one("json", json.into(), None))
}

/// A clip going on from a picture, or from the last frame of another clip.
async fn clip_request(
    dir: &Path,
    from: Option<&str>,
    prompt: String,
) -> Result<VideoRequest, String> {
    let Some(from) = from else {
        return Ok(VideoRequest::new(prompt, 768, 512, 1, MAX_CLIP_BYTES));
    };
    let png = match read(dir, from, "png").await {
        Ok(png) => png,
        Err(_) => read(dir, from, LAST_FRAME).await?,
    };
    let (width, height) = clip_size(&png);
    let max = MAX_CLIP_BYTES;
    Ok(VideoRequest::image_to_video(
        png, prompt, width, height, 1, max,
    ))
}

async fn animate(
    engines: &Engines,
    req: VideoRequest,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let made = engines.videos().await?.generate(req, cancel).await;
    let made = made.map_err(|e| e.to_string())?;
    let mut files = Made::one("mp4", made.bytes.clone(), Some(made.seed));
    let last = blocking(move || last_frame(&made)).await?;
    files.files.extend(last.map(|png| (LAST_FRAME, png)));
    Ok(files)
}

/// The clip's last frame as a PNG, for the next clip to go on from.
fn last_frame(clip: &GeneratedClip) -> Option<Bytes> {
    let pixels = clip.raw_frames.as_ref()?.last()?.to_vec();
    let frame = image::RgbImage::from_raw(clip.width, clip.height, pixels)?;
    let mut png = Cursor::new(Vec::new());
    frame.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner().into())
}

fn unjoined(e: &Failure) -> String {
    if e.code == FailureCode::ToolUnavailable {
        "Joining clips needs ffmpeg. Install it (`sudo apt install ffmpeg`) and run this again."
            .to_owned()
    } else {
        format!("The film can't be put together: {}", e.detail)
    }
}

/// Cuts the clips together at the first one's size, and puts the sound on. A clip shorter than
/// its line holds its last frame until the line is over.
async fn film(
    id: &str,
    clips: &[String],
    music: Option<&str>,
    lines: &[Spoken],
    dir: &Path,
) -> Result<Made, String> {
    let ffmpeg = Ffmpeg::default();
    let mut paths = Vec::new();
    let mut cuts = Vec::new();
    let mut size = None;
    let mut starts_ms = 0;
    let mut sound = Soundtrack {
        music: match music {
            Some(id) => Some(recording(dir, id).await?),
            None => None,
        },
        ..Soundtrack::default()
    };
    for clip in clips {
        let path = dir.join(format!("{clip}.mp4"));
        let clip_is = ffmpeg.measure(&path).await.map_err(|e| unjoined(&e))?;
        size.get_or_insert_with(|| plan::Size::new(clip_is.width, clip_is.height));
        let mut cut = plan::Cut::new(clip_is.duration_ms);
        if let Some(line) = lines.iter().find(|l| l.clip == *clip) {
            let said = recording(dir, &line.voice).await?;
            let needs =
                LEAD_MS + TAIL_MS + ffmpeg.sound_length(&said).await.map_err(|e| unjoined(&e))?;
            cut.hold_ms = needs.saturating_sub(clip_is.duration_ms);
            sound.lines.push(Line {
                path: said,
                at_ms: starts_ms + LEAD_MS,
            });
        }
        starts_ms += cut.shown_ms();
        cuts.push(cut);
        paths.push(path);
    }
    let join = plan::join(
        size.ok_or("choose at least one clip")?,
        24,
        &Encoding::default(),
        cuts,
    );
    let silent = dir.join(format!("{id}.silent.mp4"));
    ffmpeg
        .join(&join, &paths, &silent)
        .await
        .map_err(|e| unjoined(&e))?;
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

async fn read(dir: &Path, id: &str, extension: &str) -> Result<Bytes, String> {
    tokio::fs::read(dir.join(format!("{id}.{extension}")))
        .await
        .map(Bytes::from)
        .map_err(|_| format!("the picture from “{id}” is missing"))
}

/// Traces a picture, shrinking it when it is too detailed: a painterly picture is thousands of
/// tiny shapes, and a smaller one has the bold shapes a sticker wants.
fn trace_boldly(png: &[u8], options: &TraceOptions) -> Result<VectorImage, SvgError> {
    let mut made = trace_picture(png, options);
    for side in [512, 384, 224] {
        if !matches!(made, Err(SvgError::TooComplex { .. })) {
            break;
        }
        let Ok(picture) = image::load_from_memory(png) else {
            break;
        };
        let mut small = Cursor::new(Vec::new());
        let written = picture
            .resize(side, side, FilterType::Triangle)
            .write_to(&mut small, ImageFormat::Png);
        if written.is_err() {
            break;
        }
        made = trace_picture(small.get_ref(), options);
    }
    made
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "the step crashed; the log has the details".to_owned())
}

fn language(error: &SvgError) -> String {
    if matches!(error, SvgError::Unreachable) {
        "The language model isn't answering. Start it with `make playground-text`.".into()
    } else {
        error.to_string()
    }
}

/// The clip size nearest a picture's shape, so little is cropped. Sides are multiples of 32
/// and the area stays within the clip models' 768 × 512.
fn clip_size(png: &[u8]) -> (u32, u32) {
    let side = |at: usize| {
        let bytes = png.get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    match (side(16), side(20)) {
        (Some(w), Some(h)) if w * 4 > h * 5 => (768, 512),
        (Some(w), Some(h)) if h * 4 > w * 5 => (512, 768),
        (Some(_), Some(_)) => (608, 608),
        _ => (768, 512),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_keep_the_pictures_shape() {
        let png = |w: u32, h: u32| {
            let mut bytes = vec![0; 16];
            bytes.extend(w.to_be_bytes());
            bytes.extend(h.to_be_bytes());
            bytes
        };
        assert_eq!(clip_size(&png(1024, 1024)), (608, 608));
        assert_eq!(clip_size(&png(1152, 768)), (768, 512));
        assert_eq!(clip_size(&png(768, 1152)), (512, 768));
        assert_eq!(clip_size(b"short"), (768, 512));
    }

    #[test]
    fn a_picture_too_detailed_to_trace_is_shrunk_first() {
        let busy = image::RgbImage::from_fn(512, 512, |x, y| {
            let cell = (x / 4).wrapping_mul(2_654_435_761) ^ (y / 4).wrapping_mul(1_597_334_677);
            let [a, b, c, _] = (cell ^ (cell >> 13))
                .wrapping_mul(3_266_489_917)
                .to_be_bytes();
            image::Rgb([a, b, c])
        });
        let mut png = Cursor::new(Vec::new());
        busy.write_to(&mut png, ImageFormat::Png).expect("png");
        let options = TraceOptions::default().palette(16);
        assert!(matches!(
            trace_picture(png.get_ref(), &options),
            Err(SvgError::TooComplex { .. })
        ));
        trace_boldly(png.get_ref(), &options).expect("a smaller picture traces");
    }
}
