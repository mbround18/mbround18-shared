//! What goes into a video generator and what comes out.

use std::time::Duration;

use bytes::Bytes;

use crate::{ClipPlan, VideoError};

/// The frame rate a request gets unless it asks for another.
pub const DEFAULT_FPS: u32 = 24;
/// The highest frame rate a request may ask for.
pub const MAX_FPS: u32 = 60;

/// A quality level for a clip, chosen by the caller rather than by naming a model.
///
/// Adapters map tiers to their own models; one without tiers ignores them and reports `None`.
/// The local LTX adapter maps [`Draft`](Self::Draft) to its fast 2B model, and
/// [`Preview`](Self::Preview) and [`Final`](Self::Final) to its 13B model (the preview with
/// fewer steps, so it predicts its own final at lower cost).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoTier {
    /// Fastest. With a description alone it shows the idea, not the final shot; anchored on a
    /// picture it keeps the composition.
    Draft,
    /// Cheaper than [`Final`](Self::Final) with the same model, so it predicts the final.
    Preview,
    /// The best quality the adapter offers.
    Final,
}

impl VideoTier {
    /// Its name: `draft`, `preview` or `final`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Preview => "preview",
            Self::Final => "final",
        }
    }
}

impl std::fmt::Display for VideoTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for VideoTier {
    type Err = VideoError;

    /// Parses `draft`, `preview` or `final`.
    ///
    /// # Errors
    /// [`VideoError::Invalid`] naming `tier` for any other text.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "preview" => Ok(Self::Preview),
            "final" => Ok(Self::Final),
            _ => Err(VideoError::Invalid("tier")),
        }
    }
}

/// One clip to make, from a description alone or from a picture and a description.
///
/// `Debug` prints the lengths of the description, the negative description and the picture,
/// never their contents.
#[derive(Clone, PartialEq, Eq)]
pub struct VideoRequest {
    /// What should happen in the clip.
    pub prompt: String,
    /// What to leave out; empty for none.
    pub negative_prompt: String,
    /// A PNG or JPEG to animate (its first frame); `None` for a clip from the description.
    pub image: Option<Bytes>,
    /// Width in pixels; greater than zero. Adapters add their own rules.
    pub width: u32,
    /// Height in pixels; greater than zero.
    pub height: u32,
    /// Frames in the clip; greater than zero. Adapters say which counts they make. With a
    /// [`duration`](Self::duration) or a [loop](Self::crossfade) it is the least the result
    /// keeps, and the adapter rounds up to a count it makes; see [`plan`](Self::plan).
    pub frames: u32,
    /// Frames per second written in the clip, 1 to [`MAX_FPS`] (default [`DEFAULT_FPS`]).
    pub fps: u32,
    /// `None`: the generator picks one and reports it.
    pub seed: Option<u64>,
    /// Free text for the consumer's tracing.
    pub run_label: String,
    /// The most bytes the clip may be; greater than zero. Over it is `BadOutput`.
    pub max_bytes: u64,
    /// Also return the decoded frames as RGB8 (off by default: 97 frames at 768 × 512 are
    /// 114 MB).
    pub raw_frames: bool,
    /// The least the clip lasts, at [`fps`](Self::fps); replaces `frames` as the length.
    /// `None`: `frames` is the length.
    pub duration: Option<Duration>,
    /// Loop the clip: this much of its end is cross-faded into its start and dropped, so it
    /// plays seamlessly on repeat. The length describes the result after the cross-fade.
    pub crossfade: Option<Duration>,
    /// The quality tier for this clip; `None` uses the generator's default. Adapters without
    /// tiers ignore it.
    pub tier: Option<VideoTier>,
}

impl VideoRequest {
    /// A clip from a description, at [`DEFAULT_FPS`], with no negative description, no seed
    /// and an empty run label.
    #[must_use]
    pub fn new(
        prompt: impl Into<String>,
        width: u32,
        height: u32,
        frames: u32,
        max_bytes: u64,
    ) -> Self {
        Self {
            prompt: prompt.into(),
            negative_prompt: String::new(),
            image: None,
            width,
            height,
            frames,
            fps: DEFAULT_FPS,
            seed: None,
            run_label: String::new(),
            max_bytes,
            raw_frames: false,
            duration: None,
            crossfade: None,
            tier: None,
        }
    }

    /// A clip that starts from `image` (PNG or JPEG) and follows the description. The picture
    /// is resized and centre-cropped to `width` × `height`.
    #[must_use]
    pub fn image_to_video(
        image: Bytes,
        prompt: impl Into<String>,
        width: u32,
        height: u32,
        frames: u32,
        max_bytes: u64,
    ) -> Self {
        Self {
            image: Some(image),
            ..Self::new(prompt, width, height, frames, max_bytes)
        }
    }

    /// Set what to leave out.
    #[must_use]
    pub fn with_negative_prompt(mut self, negative_prompt: impl Into<String>) -> Self {
        self.negative_prompt = negative_prompt.into();
        self
    }

    /// Set the frame rate written in the clip.
    #[must_use]
    pub const fn with_fps(mut self, fps: u32) -> Self {
        self.fps = fps;
        self
    }

    /// Fix the seed.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Label the run for tracing.
    #[must_use]
    pub fn with_run_label(mut self, run_label: impl Into<String>) -> Self {
        self.run_label = run_label.into();
        self
    }

    /// Make the clip last at least `duration`, at the request's frame rate; the adapter rounds
    /// up to a frame count it makes. Also sets [`frames`](Self::frames) to the frames that
    /// takes at the current rate.
    #[must_use]
    pub fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        if let Ok(plan) = ClipPlan::new(self.frames, self.fps, Some(duration), None) {
            self.frames = plan.keep;
        }
        self
    }

    /// Loop the clip, cross-fading `crossfade` of its end into its start (1 s is a good
    /// default). The clip's length is what is left after the cross-fade.
    #[must_use]
    pub const fn with_loop(mut self, crossfade: Duration) -> Self {
        self.crossfade = Some(crossfade);
        self
    }

    /// How many frames to make and keep for this request: see [`ClipPlan`].
    ///
    /// # Errors
    /// [`VideoError::Invalid`] naming `duration` (zero, or too long to count in frames) or
    /// `loop` (zero, under half a frame, or more than half of the frames made).
    pub fn plan(&self) -> Result<ClipPlan, VideoError> {
        ClipPlan::new(self.frames, self.fps, self.duration, self.crossfade)
    }

    /// Render this clip at `tier`, whatever the generator's default.
    #[must_use]
    pub const fn with_tier(mut self, tier: VideoTier) -> Self {
        self.tier = Some(tier);
        self
    }

    /// Also return the decoded frames ([`GeneratedClip::raw_frames`]).
    #[must_use]
    pub const fn with_raw_frames(mut self) -> Self {
        self.raw_frames = true;
        self
    }

    /// Checks what every adapter shares, before anything reaches a backend.
    ///
    /// # Errors
    /// [`VideoError::Invalid`] naming `width`, `height`, `frames`, `max_bytes` (zero), `fps`
    /// (outside 1 to [`MAX_FPS`]), or `duration` or `loop` (see [`plan`](Self::plan)).
    pub fn validate(&self) -> Result<(), VideoError> {
        if self.width == 0 {
            Err(VideoError::Invalid("width"))
        } else if self.height == 0 {
            Err(VideoError::Invalid("height"))
        } else if self.frames == 0 {
            Err(VideoError::Invalid("frames"))
        } else if self.fps == 0 || self.fps > MAX_FPS {
            Err(VideoError::Invalid("fps"))
        } else if self.max_bytes == 0 {
            Err(VideoError::Invalid("max_bytes"))
        } else {
            self.plan().map(|_| ())
        }
    }
}

impl std::fmt::Debug for VideoRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoRequest")
            .field("prompt_chars", &self.prompt.chars().count())
            .field(
                "negative_prompt_chars",
                &self.negative_prompt.chars().count(),
            )
            .field("image_bytes", &self.image.as_ref().map(Bytes::len))
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frames", &self.frames)
            .field("fps", &self.fps)
            .field("seed", &self.seed)
            .field("run_label", &self.run_label)
            .field("max_bytes", &self.max_bytes)
            .field("raw_frames", &self.raw_frames)
            .field("duration", &self.duration)
            .field("crossfade", &self.crossfade)
            .field("tier", &self.tier)
            .finish()
    }
}

/// A clip made. `Debug` prints byte and frame counts, not the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct GeneratedClip {
    /// The encoded clip, at most the request's `max_bytes`.
    pub bytes: Bytes,
    /// Its media type: `video/mp4`.
    pub content_type: &'static str,
    /// Frames in the clip.
    pub frames: u32,
    /// Frame rate written in the clip.
    pub fps: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The seed used.
    pub seed: u64,
    /// RGB8 frames (`width × height × 3` bytes each), when the request asked for them.
    pub raw_frames: Option<Vec<Bytes>>,
    /// The tier that rendered the clip; `None` from an adapter without tiers.
    pub tier: Option<VideoTier>,
    /// The model that rendered the clip, e.g. `ltx-video-0.9.8-13b-distilled`, or `mem`.
    pub model: String,
}

impl std::fmt::Debug for GeneratedClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeneratedClip")
            .field("bytes", &self.bytes.len())
            .field("content_type", &self.content_type)
            .field("frames", &self.frames)
            .field("fps", &self.fps)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("seed", &self.seed)
            .field("raw_frames", &self.raw_frames.as_ref().map(Vec::len))
            .field("tier", &self.tier)
            .field("model", &self.model)
            .finish()
    }
}

impl GeneratedClip {
    /// How long the clip plays: `frames / fps` (whole nanoseconds, rounded down).
    #[must_use]
    pub fn duration(&self) -> Duration {
        if self.fps == 0 {
            return Duration::ZERO;
        }
        let nanos = u128::from(self.frames) * 1_000_000_000 / u128::from(self.fps);
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }
}

/// What a video generator says about itself, for provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoGeneratorInfo {
    /// The adapter: `mem` or `local-ltx` for the shipped ones.
    pub adapter: &'static str,
    /// The model, e.g. `ltx-video-0.9.8-2b-distilled`.
    pub model: String,
    /// The model's licence, e.g. `LTXV Open Weights License 0.X`; empty for `mem`.
    pub licence: String,
    /// `sha256:<hex>` over the weight files' names, sizes and headers; empty for `mem`.
    pub fingerprint: String,
    /// The default tier, which `model`, `licence` and `fingerprint` describe; `None` for an
    /// adapter without tiers.
    pub tier: Option<VideoTier>,
}
