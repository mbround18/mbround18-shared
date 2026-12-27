//! Runs one step: reads what it needs from the run's folder and returns the files it made.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use image::{ImageFormat, imageops::FilterType};
use mbr_audiogen::{AudioError, MusicRequest, SpeechRequest, Voice, VoiceProfile, VoiceRequest};
use mbr_imagegen::{CancellationToken, GenerateRequest, ImageGenerator};
use mbr_svggen::{
    AuthorGenerator, Message, SvgError, SvgGenerator, SvgRequest, TraceGenerator, TraceOptions,
    VectorImage, trace_picture,
};
use mbr_typst::LogoFormat;
use mbr_videogen::{GeneratedClip, VideoError, VideoGenerator, VideoRequest};

use crate::board;
use crate::engines::Engines;
use crate::film::film;
use crate::library::Library;
use crate::pipeline::{Step, StepKind, SvgRoute, expand};
use crate::sounds::Sounds;

const SYSTEM: &str = "You write for a tabletop fantasy game: warm, vivid and specific. Answer \
    with only the text asked for, in plain sentences. No headings, no markdown, no preamble.";
const MAX_IMAGE_BYTES: u64 = 32 << 20;
/// The extension of a clip's last frame.
const LAST_FRAME: &str = "last.png";
const MAX_CLIP_BYTES: u64 = 64 << 20;

/// What a step made: files named `<step id>.<extension>`.
#[derive(Debug, Default)]
pub(crate) struct Made {
    /// Extension and contents.
    pub files: Vec<(&'static str, Bytes)>,
    /// The seed used, where there is one.
    pub seed: Option<u64>,
}

impl Made {
    pub(crate) fn one(extension: &'static str, bytes: Bytes, seed: Option<u64>) -> Self {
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
pub(crate) struct Files<'a> {
    /// The run's folder.
    pub dir: &'a Path,
    /// The recordings people have added.
    pub sounds: &'a Sounds,
    /// The characters and places.
    pub library: &'a Library,
}

/// Runs `step` in the run's folder; `words` holds the text steps' answers so far.
///
/// # Errors
/// What went wrong, for the person at the page.
pub(crate) async fn run(
    engines: &Engines,
    step: &Step,
    Files {
        dir,
        sounds,
        library,
    }: Files<'_>,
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
            storyboard(engines, library, &expand(idea, words), *shots, cancel).await
        }
        StepKind::Film {
            clips,
            music,
            lines,
            cuts,
        } => {
            let sound = (music.as_deref(), &lines[..]);
            film(&step.id, clips, sound, cuts, dir).await
        }
        StepKind::Sound { file, .. } => {
            let (extension, bytes) = sounds.read(file).await?;
            Ok(Made::one(extension, bytes, None))
        }
        StepKind::Music {
            prompt,
            seconds,
            seed,
        } => compose(engines, expand(prompt, words), *seconds, *seed, cancel).await,
        StepKind::Voice {
            line,
            voice,
            speaker,
        } => {
            let theirs = library.voice(speaker.as_ref()).await?;
            let voice = theirs.or_else(|| voice.clone().map(Voice::Preset));
            speak(engines, expand(line, words), voice, cancel).await
        }
        StepKind::Voices { description, line } => {
            make_voices(engines, description, line, cancel).await
        }
        StepKind::Image {
            prompt,
            width,
            height,
            seed,
            set,
        } => {
            let (prompt, references) = library.painting(expand(prompt, words), set).await?;
            let req = GenerateRequest::new(prompt, *width, *height, MAX_IMAGE_BYTES)
                .with_references(references);
            paint(engines, req, *seed, cancel).await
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
            cast,
        } => {
            let prompt = library.motion(expand(prompt, words), cast).await?;
            let req = clip_request(dir, from.as_deref(), prompt).await?;
            let mut req = lasting(req, *seconds, *looping).with_tier((*tier).into());
            req.seed = *seed;
            animate(engines, req, cancel).await
        }
        StepKind::Card { title, body, from } => {
            let (title, body) = (expand(title, words), expand(body, words));
            card(title, body, from.as_deref(), dir).await
        }
    }
}

async fn paint(
    engines: &Engines,
    mut req: GenerateRequest,
    seed: Option<u64>,
    cancel: CancellationToken,
) -> Result<Made, String> {
    req.seed = seed;
    let painter = engines.images(!req.references.is_empty()).await?;
    let made = painter.generate(req, cancel).await;
    let made = made.map_err(|e| e.to_string())?;
    Ok(Made::one("png", made.bytes, made.seed_used))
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
            let tracer = TraceGenerator::builder(engines.images(false).await?).finish();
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
    voice: Option<Voice>,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let mut req = SpeechRequest::new(text);
    let made = if matches!(voice, Some(Voice::Profile(_))) {
        // Another take of a line should be another take.
        req.seed = Some(any_seed());
        req.voice = voice;
        let made = engines.voice_reader().speak(req, cancel).await;
        made.map_err(|e| audio(&e, "voice maker", "playground-voices"))?
    } else {
        req.voice = voice;
        let made = engines.voice().speak(req, cancel).await;
        made.map_err(|e| audio(&e, "narrator", "playground-voice"))?
    };
    Ok(Made::one(made.format.extension(), made.bytes, made.seed))
}

/// Small enough for a page's numbers.
fn any_seed() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().0 >> 33
}

/// Each voice is a profile to keep and its sample to listen to.
async fn make_voices(
    engines: &Engines,
    description: &str,
    line: &str,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let mut files = Vec::new();
    for (profile, sample) in [
        ("1.json", "1.wav"),
        ("2.json", "2.wav"),
        ("3.json", "3.wav"),
    ] {
        let request = VoiceRequest::new(description, line, any_seed());
        let made = VoiceProfile::design(engines.voice_designer(), request, cancel.clone()).await;
        let made = made.map_err(|e| audio(&e, "voice maker", "playground-voices"))?;
        files.push((profile, made.to_json().into()));
        files.push((sample, made.sample().clone()));
    }
    Ok(Made { files, seed: None })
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
    library: &Library,
    idea: &str,
    shots: u32,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let model = engines.text().await?;
    let made = board::plan(&*model, idea, shots, &library.everything().await, cancel).await;
    let board = made.map_err(|e| language(&e))?.ok_or(
        "The language model didn't answer with a storyboard. Try again, or ask for fewer shots.",
    )?;
    let json = serde_json::to_vec_pretty(&board).map_err(|e| e.to_string())?;
    Ok(Made::one("json", json.into(), None))
}

/// A clip going on from a picture, or from the last frame of another clip.
/// Even at rest the painter and the composer each keep some of the card.
const NO_ROOM: &str = "There isn't enough free memory on the graphics card for a clip, which needs \
    about 19 GB. Your pictures and sound are kept. Close other apps that use the card, or run \
    “make playground-stop” now that the painting is done, then make the film again.";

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

fn lasting(req: VideoRequest, seconds: u32, looping: bool) -> VideoRequest {
    let req = req
        .with_duration(Duration::from_secs(u64::from(seconds)))
        .with_raw_frames();
    if looping {
        req.with_loop(Duration::from_secs(1))
    } else {
        req
    }
}

async fn animate(
    engines: &Engines,
    req: VideoRequest,
    cancel: CancellationToken,
) -> Result<Made, String> {
    let made = engines.videos().await?.generate(req, cancel).await;
    let made = made.map_err(|e| match e {
        VideoError::OutOfMemory => NO_ROOM.to_owned(),
        e => e.to_string(),
    })?;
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

pub(crate) async fn blocking<T: Send + 'static>(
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
