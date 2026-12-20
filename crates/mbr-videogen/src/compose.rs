//! `Scene`: a picture made by any image generator, animated by any video generator (spec 024).
//!
//! A scene describes a clip in two parts: what the first frame shows (the *picture
//! description*, for an [`ImageGenerator`]) and what happens in it (the *motion description*,
//! for a [`VideoGenerator`]). Rendering makes one or more candidate pictures, picks one,
//! and animates it into a clip of the asked length, looping if asked.
//!
//! ```
//! # #[cfg(feature = "mem")]
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), mbr_videogen::VideoError> {
//! use std::time::Duration;
//! use mbr_imagegen::MemGenerator;
//! use mbr_videogen::{CancellationToken, MemVideoGenerator, Scene};
//!
//! let clip = Scene::new("she lifts the teacup, sips, and smiles; static camera")
//!     .picture_prompt("a tiefling drinking tea in a bustling tavern")
//!     .duration(Duration::from_secs(10))
//!     .looping()
//!     .render(&MemGenerator::new(), &MemVideoGenerator::new(), CancellationToken::new())
//!     .await?;
//! assert!(clip.clip.duration() >= Duration::from_secs(10));
//! # Ok(())
//! # }
//! # #[cfg(not(feature = "mem"))]
//! # fn main() {}
//! ```

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use mbr_imagegen::{GenerateError, GenerateRequest, GeneratedImage, ImageGenerator};
use tracing::Instrument;

use crate::{
    CancellationToken, GeneratedClip, Result, VideoError, VideoGenerator, VideoRequest, VideoTier,
};

/// The most candidate pictures a scene makes.
pub const MAX_CANDIDATES: u32 = 8;
/// The longest side a default picture size reaches.
pub const MAX_PICTURE_SIDE: u32 = 1280;
const DEFAULT_SIZE: (u32, u32) = (768, 512);
const DEFAULT_DURATION: Duration = Duration::from_secs(4);
const DEFAULT_LOOP: Duration = Duration::from_secs(1);
const CLIP_BYTES: u64 = 64 << 20;
const PICTURE_BYTES: u64 = 32 << 20;

type Chooser = Arc<dyn Fn(&[GeneratedImage]) -> usize + Send + Sync>;
type Progress = Arc<dyn Fn(SceneProgress) + Send + Sync>;

/// Where a scene's rendering is, for [`Scene::on_progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SceneProgress {
    /// Making candidate picture `index` (1-based) of `of`.
    Picture {
        /// This candidate, from 1.
        index: u32,
        /// How many candidates.
        of: u32,
    },
    /// The chooser picked candidate `index` (0-based).
    Chosen {
        /// The candidate picked.
        index: usize,
    },
    /// Making the clip (looping and encoding included).
    Animating,
    /// The clip is made.
    Done,
}

/// A rendered scene: the clip, and the picture it started from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SceneClip {
    /// The clip.
    pub clip: GeneratedClip,
    /// The picture animated, made or supplied; `None` for a clip from the motion alone.
    pub picture: Option<Bytes>,
    /// Every candidate picture made, in order (empty when none were made).
    pub candidates: Vec<GeneratedImage>,
    /// The candidate animated, when candidates were made.
    pub chosen: Option<usize>,
    /// The scene's seed: candidate `i` used `seed + i`, the clip used `seed`.
    pub seed: u64,
}

/// A clip described as a first picture and a motion; see the [module docs](self).
///
/// Defaults: 768 × 512, 4 s at 24 fps, no loop, one candidate, a random seed. `Debug` prints
/// the descriptions' lengths, never their text.
#[derive(Clone)]
pub struct Scene {
    motion: String,
    picture_prompt: Option<String>,
    picture: Option<Bytes>,
    negative_prompt: String,
    size: (u32, u32),
    picture_size: Option<(u32, u32)>,
    duration: Duration,
    crossfade: Option<Duration>,
    fps: u32,
    candidates: u32,
    chooser: Option<Chooser>,
    seed: Option<u64>,
    progress: Option<Progress>,
    raw_frames: bool,
    tier: Option<VideoTier>,
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("motion_chars", &self.motion.chars().count())
            .field(
                "picture_prompt_chars",
                &self.picture_prompt.as_ref().map(|p| p.chars().count()),
            )
            .field("picture_bytes", &self.picture.as_ref().map(Bytes::len))
            .field(
                "negative_prompt_chars",
                &self.negative_prompt.chars().count(),
            )
            .field("size", &self.size)
            .field("picture_size", &self.picture_dims())
            .field("duration", &self.duration)
            .field("crossfade", &self.crossfade)
            .field("fps", &self.fps)
            .field("candidates", &self.candidates)
            .field("chooser", &self.chooser.is_some())
            .field("seed", &self.seed)
            .field("progress", &self.progress.is_some())
            .field("raw_frames", &self.raw_frames)
            .field("tier", &self.tier)
            .finish()
    }
}

impl Scene {
    /// A scene whose clip shows `motion` (what happens; the camera too).
    #[must_use]
    pub fn new(motion: impl Into<String>) -> Self {
        Self {
            motion: motion.into(),
            picture_prompt: None,
            picture: None,
            negative_prompt: String::new(),
            size: DEFAULT_SIZE,
            picture_size: None,
            duration: DEFAULT_DURATION,
            crossfade: None,
            fps: crate::DEFAULT_FPS,
            candidates: 1,
            chooser: None,
            seed: None,
            progress: None,
            raw_frames: false,
            tier: None,
        }
    }

    /// Describe the first frame: an image generator makes it, then it is animated. Without
    /// this (or [`picture`](Self::picture)) the clip comes from the motion alone.
    #[must_use]
    pub fn picture_prompt(mut self, scene: impl Into<String>) -> Self {
        self.picture_prompt = Some(scene.into());
        self
    }

    /// Animate this picture (PNG or JPEG) instead of making one.
    #[must_use]
    pub fn picture(mut self, png: Bytes) -> Self {
        self.picture = Some(png);
        self
    }

    /// What to leave out, for both generators.
    #[must_use]
    pub fn negative_prompt(mut self, text: impl Into<String>) -> Self {
        self.negative_prompt = text.into();
        self
    }

    /// The clip's size (default 768 × 512); the video generator's own rules apply.
    #[must_use]
    pub const fn size(mut self, width: u32, height: u32) -> Self {
        self.size = (width, height);
        self
    }

    /// The picture's size. Default: the clip's size × 1.5, in multiples of 16, the longer side
    /// at most [`MAX_PICTURE_SIDE`] (768 × 512 gives 1152 × 768); the video generator scales
    /// and centre-crops it to the clip.
    #[must_use]
    pub const fn picture_size(mut self, width: u32, height: u32) -> Self {
        self.picture_size = Some((width, height));
        self
    }

    /// How long the clip lasts at least (default 4 s); after the cross-fade when looping.
    #[must_use]
    pub const fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Loop the clip with a 1 s cross-fade.
    #[must_use]
    pub const fn looping(self) -> Self {
        self.crossfade(DEFAULT_LOOP)
    }

    /// Loop the clip, cross-fading `crossfade` of its end into its start.
    #[must_use]
    pub const fn crossfade(mut self, crossfade: Duration) -> Self {
        self.crossfade = Some(crossfade);
        self
    }

    /// The clip's frame rate (default 24).
    #[must_use]
    pub const fn fps(mut self, fps: u32) -> Self {
        self.fps = fps;
        self
    }

    /// Make `n` candidate pictures (1 to [`MAX_CANDIDATES`], default 1) and animate the one
    /// the [chooser](Self::choose) picks.
    #[must_use]
    pub const fn candidates(mut self, n: u32) -> Self {
        self.candidates = n;
        self
    }

    /// Pick the candidate to animate (default: the first). An index out of range fails the
    /// render with `Invalid("chosen candidate")` before animating.
    #[must_use]
    pub fn choose(
        mut self,
        f: impl Fn(&[GeneratedImage]) -> usize + Send + Sync + 'static,
    ) -> Self {
        self.chooser = Some(Arc::new(f));
        self
    }

    /// Fix the seed: candidate `i` uses `seed + i` and the clip uses `seed`.
    #[must_use]
    pub const fn seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Also return the clip's frames as RGB8 ([`GeneratedClip::raw_frames`]), after the loop.
    #[must_use]
    pub const fn raw_frames(mut self) -> Self {
        self.raw_frames = true;
        self
    }

    /// Renders the clip at `tier` (draft, preview or final) whatever the video generator's
    /// default; the pictures are unaffected.
    #[must_use]
    pub const fn tier(mut self, tier: VideoTier) -> Self {
        self.tier = Some(tier);
        self
    }

    /// Called as the render moves on; see [`SceneProgress`].
    #[must_use]
    pub fn on_progress(mut self, f: impl Fn(SceneProgress) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(f));
        self
    }

    /// Makes the picture with `images` (unless supplied or not described), then the clip with
    /// `videos`. Cancelling `cancel` stops either phase.
    ///
    /// # Errors
    /// [`VideoError::Invalid`] naming `candidates` or `chosen candidate`, or any request field
    /// (checked before any picture is made); the image generator's errors with their codes
    /// kept ([`From<GenerateError>`](VideoError#impl-From<GenerateError>-for-VideoError));
    /// the video generator's errors.
    pub async fn render<I: ImageGenerator, V: VideoGenerator>(
        &self,
        images: &I,
        videos: &V,
        cancel: CancellationToken,
    ) -> Result<SceneClip> {
        let seed = self.seed.unwrap_or_else(random_seed);
        let span = self.span(seed);
        let result = async {
            self.check()?;
            let (candidates, chosen) = if self.picture.is_none() && self.picture_prompt.is_some() {
                self.pictures(images, seed, &cancel).await?
            } else {
                (Vec::new(), None)
            };
            let picture = chosen
                .map(|i| candidates[i].bytes.clone())
                .or_else(|| self.picture.clone());
            self.animate(videos, picture, candidates, chosen, seed, &cancel)
                .await
        }
        .instrument(span.clone())
        .await;
        record(&span, &result);
        result
    }

    /// Makes the clip with `videos` alone: for a scene with a supplied
    /// [`picture`](Self::picture) or no picture description.
    ///
    /// # Errors
    /// `Invalid("picture generator")` when the scene describes a picture to make; otherwise as
    /// [`render`](Self::render).
    pub async fn render_video<V: VideoGenerator>(
        &self,
        videos: &V,
        cancel: CancellationToken,
    ) -> Result<SceneClip> {
        let seed = self.seed.unwrap_or_else(random_seed);
        let span = self.span(seed);
        let result = async {
            if self.picture.is_none() && self.picture_prompt.is_some() {
                return Err(VideoError::Invalid("picture generator"));
            }
            self.check()?;
            self.animate(
                videos,
                self.picture.clone(),
                Vec::new(),
                None,
                seed,
                &cancel,
            )
            .await
        }
        .instrument(span.clone())
        .await;
        record(&span, &result);
        result
    }

    /// The picture size to ask for.
    fn picture_dims(&self) -> (u32, u32) {
        self.picture_size.unwrap_or_else(|| {
            let (w, h) = self.size;
            let long = u64::from(w.max(h)).max(1);
            // scale = min(3/2, MAX/long), as a fraction num/den.
            let (num, den) = if long * 3 / 2 > u64::from(MAX_PICTURE_SIDE) {
                (u64::from(MAX_PICTURE_SIDE), long)
            } else {
                (3, 2)
            };
            let side = |v: u32| {
                let scaled = (u64::from(v) * num + den / 2) / den;
                let rounded = ((scaled + 8) / 16 * 16).clamp(16, u64::from(MAX_PICTURE_SIDE));
                u32::try_from(rounded).unwrap_or(MAX_PICTURE_SIDE)
            };
            (side(w), side(h))
        })
    }

    /// The video request, with `picture` as its first frame when there is one.
    fn request(&self, picture: Option<Bytes>, seed: u64) -> VideoRequest {
        let (w, h) = self.size;
        let req = VideoRequest::new(self.motion.clone(), w, h, 1, CLIP_BYTES)
            .with_negative_prompt(self.negative_prompt.clone())
            .with_fps(self.fps)
            .with_seed(seed)
            .with_run_label("scene")
            .with_duration(self.duration);
        let req = match self.crossfade {
            Some(c) => req.with_loop(c),
            None => req,
        };
        VideoRequest {
            image: picture,
            raw_frames: self.raw_frames,
            tier: self.tier,
            ..req
        }
    }

    /// Everything that can be refused before any work.
    fn check(&self) -> Result<()> {
        if !(1..=MAX_CANDIDATES).contains(&self.candidates) {
            return Err(VideoError::Invalid("candidates"));
        }
        self.request(None, 0).validate()
    }

    async fn pictures<I: ImageGenerator>(
        &self,
        images: &I,
        seed: u64,
        cancel: &CancellationToken,
    ) -> Result<(Vec<GeneratedImage>, Option<usize>)> {
        let (w, h) = self.picture_dims();
        let prompt = self.picture_prompt.clone().unwrap_or_default();
        let mut made = Vec::with_capacity(self.candidates as usize);
        for i in 0..self.candidates {
            if cancel.is_cancelled() {
                return Err(VideoError::Cancelled);
            }
            self.report(SceneProgress::Picture {
                index: i + 1,
                of: self.candidates,
            });
            let req = GenerateRequest::new(prompt.clone(), w, h, PICTURE_BYTES)
                .with_negative_prompt(self.negative_prompt.clone())
                .with_seed(seed.wrapping_add(u64::from(i)))
                .with_run_label("scene");
            made.push(images.generate(req, cancel.clone()).await?);
        }
        let index = self.chooser.as_ref().map_or(0, |choose| choose(&made));
        if index >= made.len() {
            return Err(VideoError::Invalid("chosen candidate"));
        }
        self.report(SceneProgress::Chosen { index });
        Ok((made, Some(index)))
    }

    async fn animate<V: VideoGenerator>(
        &self,
        videos: &V,
        picture: Option<Bytes>,
        candidates: Vec<GeneratedImage>,
        chosen: Option<usize>,
        seed: u64,
        cancel: &CancellationToken,
    ) -> Result<SceneClip> {
        if cancel.is_cancelled() {
            return Err(VideoError::Cancelled);
        }
        self.report(SceneProgress::Animating);
        let clip = videos
            .generate(self.request(picture.clone(), seed), cancel.clone())
            .await?;
        self.report(SceneProgress::Done);
        tracing::Span::current().record("videogen.frames", clip.frames);
        Ok(SceneClip {
            clip,
            picture,
            candidates,
            chosen,
            seed,
        })
    }

    fn report(&self, progress: SceneProgress) {
        if let SceneProgress::Chosen { index } = progress {
            tracing::Span::current().record("videogen.chosen", index);
        }
        if let Some(f) = &self.progress {
            f(progress);
        }
    }

    fn span(&self, seed: u64) -> tracing::Span {
        tracing::info_span!(
            "videogen.scene",
            videogen.candidates = if self.picture.is_none() && self.picture_prompt.is_some() {
                self.candidates
            } else {
                0
            },
            videogen.chosen = tracing::field::Empty,
            videogen.frames = tracing::field::Empty,
            videogen.seed = seed,
            outcome = tracing::field::Empty,
        )
    }
}

fn record(span: &tracing::Span, result: &Result<SceneClip>) {
    span.record(
        "outcome",
        match result {
            Ok(_) => "ok",
            Err(e) => e.code(),
        },
    );
}

/// A seed for a scene that has none.
fn random_seed() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    RandomState::new().hash_one(nanos) & u64::from(u32::MAX)
}

impl From<GenerateError> for VideoError {
    /// Keeps the code: `Refused` becomes [`VideoError::Refused`] (`workflow_refused`), and
    /// every other kind its namesake.
    fn from(e: GenerateError) -> Self {
        match e {
            GenerateError::Unreachable => Self::Unreachable,
            GenerateError::Busy => Self::Busy,
            GenerateError::Refused(reason) => Self::Refused(reason),
            GenerateError::OutOfMemory => Self::OutOfMemory,
            GenerateError::Timeout => Self::Timeout,
            GenerateError::Cancelled => Self::Cancelled,
            GenerateError::BadOutput(reason) => Self::BadOutput(reason),
            GenerateError::Protocol(reason) => Self::Protocol(reason),
            GenerateError::Invalid(field) => Self::Invalid(field),
            other => Self::Protocol(other.to_string()),
        }
    }
}
