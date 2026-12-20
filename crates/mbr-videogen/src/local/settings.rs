//! Settings for the local video generator and the request rules it enforces before any GPU
//! work: sizes, frame counts and the frame rate.

use std::path::PathBuf;

use super::variant::Variant;
use crate::{VideoError, VideoRequest, VideoTier};

/// The smallest side accepted, in pixels.
pub const MIN_SIDE: u32 = 256;
/// Sides must be a multiple of this, in pixels (the VAE's spatial factor of 32).
pub const SIDE_STEP: u32 = 32;
/// The fewest frames in a clip.
pub const MIN_FRAMES: u32 = 9;
/// Frame counts are `FRAME_STEP · n + 1` (the VAE's temporal factor of 8).
pub const FRAME_STEP: u32 = 8;
/// The default largest clip area: 768 × 512.
pub const DEFAULT_MAX_PIXELS: u32 = 768 * 512;
/// The default longest clip: 97 frames, about 4 s at 24 fps.
pub const DEFAULT_MAX_FRAMES: u32 = 97;
/// The longest clip measured to fit a 24 GB GPU at 768 × 512 (about 11 s at 24 fps), set by
/// [`long_clips`](super::LocalVideoGeneratorBuilder::long_clips).
pub const LONG_CLIP_FRAMES: u32 = 265;

/// Everything [`LocalVideoGenerator`](super::LocalVideoGenerator) needs, with the spike's
/// defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalSettings {
    pub(crate) model_dir: PathBuf,
    pub(crate) steps: u32,
    pub(crate) max_pixels: u32,
    pub(crate) max_frames: u32,
    pub(crate) encoding_cache: usize,
    /// Bits per second; 0 for [`default_bitrate`](super::default_bitrate).
    pub(crate) bitrate: u32,
    pub(crate) device: usize,
    /// The tier for requests that do not ask for one.
    pub(crate) tier: VideoTier,
}

impl LocalSettings {
    pub(crate) const fn new(model_dir: PathBuf) -> Self {
        Self {
            model_dir,
            steps: 7,
            max_pixels: DEFAULT_MAX_PIXELS,
            max_frames: DEFAULT_MAX_FRAMES,
            encoding_cache: 32,
            bitrate: 0,
            device: 0,
            tier: VideoTier::Draft,
        }
    }

    /// Checks the settings themselves, at build time.
    pub(crate) const fn check(&self) -> Result<(), &'static str> {
        if !is_frame_count(self.max_frames) {
            Err("max_frames")
        } else if self.max_pixels < MIN_SIDE * MIN_SIDE {
            Err("max_pixels")
        } else {
            Ok(())
        }
    }

    /// Checks a request against these settings as `variant` would run it (the 13B is capped at
    /// what fits, see [`Variant::limits`]), after the port's own rules, and returns the frames
    /// to make and the frames to cross-fade away.
    ///
    /// A plain frame count must be one the model makes (`InvalidFrames` otherwise, as before
    /// spec 024). With a duration or a loop, the count is rounded up to the next `8k + 1`;
    /// over `max_frames` is `TooLong`.
    pub(crate) fn validate(
        &self,
        req: &VideoRequest,
        variant: Variant,
    ) -> Result<(u32, u32), VideoError> {
        let (max_pixels, max_frames) = variant.limits(self.max_pixels, self.max_frames);
        validate_size(req.width, req.height, max_pixels)?;
        let plan = req.plan()?;
        if plan.strict {
            validate_frames(plan.keep, max_frames)?;
            return Ok((plan.keep, 0));
        }
        let made = round_up_frames(plan.make_at_least);
        if made > max_frames {
            return Err(VideoError::TooLong { max_frames });
        }
        Ok((made, plan.crossfade))
    }
}

/// The smallest frame count the model makes that is at least `n`.
#[must_use]
pub const fn round_up_frames(n: u32) -> u32 {
    nearest_frame_counts(n).1
}

/// Whether `n` is a frame count the model makes: `8k + 1`, at least [`MIN_FRAMES`].
#[must_use]
pub const fn is_frame_count(n: u32) -> bool {
    n >= MIN_FRAMES && n % FRAME_STEP == 1
}

/// The nearest frame counts the model makes at or below `n` and at or above it, with no upper
/// limit: 100 → (97, 105), 97 → (97, 97), anything up to 9 → (9, 9). The upper count
/// saturates at `u32::MAX`.
#[must_use]
pub const fn nearest_frame_counts(n: u32) -> (u32, u32) {
    if n <= MIN_FRAMES {
        return (MIN_FRAMES, MIN_FRAMES);
    }
    let below = (n - 1) / FRAME_STEP * FRAME_STEP + 1;
    if below == n {
        (n, n)
    } else {
        (below, below.saturating_add(FRAME_STEP))
    }
}

/// `frames` is `8k + 1` from [`MIN_FRAMES`] to `max`.
///
/// # Errors
/// [`VideoError::InvalidFrames`] naming the nearest valid counts within that range.
pub(crate) fn validate_frames(frames: u32, max: u32) -> Result<(), VideoError> {
    if is_frame_count(frames) && frames <= max {
        return Ok(());
    }
    let (below, above) = nearest_frame_counts(frames);
    let clamp = |v: u32| v.min(max);
    Err(VideoError::InvalidFrames {
        requested: frames,
        below: clamp(below),
        above: clamp(above),
    })
}

/// `width` × `height` is usable: both multiples of [`SIDE_STEP`], each at least
/// [`MIN_SIDE`], and the area at most `max_pixels`.
///
/// # Errors
/// [`VideoError::Invalid`] with `"size"` otherwise.
pub(crate) fn validate_size(width: u32, height: u32, max_pixels: u32) -> Result<(), VideoError> {
    let side = |v: u32| v.is_multiple_of(SIDE_STEP) && v >= MIN_SIDE;
    let area = u64::from(width) * u64::from(height);
    if side(width) && side(height) && area <= u64::from(max_pixels) {
        Ok(())
    } else {
        Err(VideoError::Invalid("size"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_loops_round_up_and_respect_the_limit() {
        use std::time::Duration;
        let s = LocalSettings::new("/m".into());
        let req = |frames| VideoRequest::new("x", 768, 512, frames, 1 << 20);
        // Strict: unchanged rules.
        assert_eq!(s.validate(&req(97), Variant::Ltx2b), Ok((97, 0)));
        assert!(matches!(
            s.validate(&req(100), Variant::Ltx2b),
            Err(VideoError::InvalidFrames { .. })
        ));
        // 2 s at 24 fps = 48 frames → 49.
        assert_eq!(
            s.validate(
                &req(9).with_duration(Duration::from_secs(2)),
                Variant::Ltx2b
            ),
            Ok((49, 0))
        );
        // The tavern: 240 + 24 = 264 → 265, over the default 97.
        let tavern = req(9)
            .with_duration(Duration::from_secs(10))
            .with_loop(Duration::from_secs(1));
        assert_eq!(
            s.validate(&tavern, Variant::Ltx2b),
            Err(VideoError::TooLong { max_frames: 97 })
        );
        let mut long = LocalSettings::new("/m".into());
        long.max_frames = LONG_CLIP_FRAMES;
        assert_eq!(long.validate(&tavern, Variant::Ltx2b), Ok((265, 24)));
        // The 13B is capped at 121 frames whatever the builder allows.
        assert_eq!(
            long.validate(&tavern, Variant::Ltx13b),
            Err(VideoError::TooLong { max_frames: 121 })
        );
        assert_eq!(long.validate(&req(121), Variant::Ltx13b), Ok((121, 0)));
        let big = VideoRequest::new("x", 1024, 576, 97, 1 << 20);
        assert_eq!(
            long.validate(&big, Variant::Ltx13b),
            Err(VideoError::Invalid("size"))
        );
        assert_eq!(round_up_frames(1), 9);
        assert_eq!(round_up_frames(264), 265);
    }

    #[test]
    fn nearest_counts() {
        assert_eq!(nearest_frame_counts(100), (97, 105));
        assert_eq!(nearest_frame_counts(97), (97, 97));
        assert_eq!(nearest_frame_counts(1), (9, 9));
        assert_eq!(nearest_frame_counts(8), (9, 9));
        assert_eq!(nearest_frame_counts(0), (9, 9));
        assert_eq!(nearest_frame_counts(10), (9, 17));
        assert_eq!(nearest_frame_counts(u32::MAX), (u32::MAX - 6, u32::MAX)); // saturates
    }

    #[test]
    fn frames_are_8n_plus_1_up_to_the_maximum() {
        for n in [9, 17, 49, 97] {
            assert_eq!(validate_frames(n, DEFAULT_MAX_FRAMES), Ok(()), "{n}");
        }
        assert_eq!(
            validate_frames(105, DEFAULT_MAX_FRAMES),
            Err(VideoError::InvalidFrames {
                requested: 105,
                below: 97,
                above: 97
            })
        );
        assert_eq!(
            validate_frames(100, 257),
            Err(VideoError::InvalidFrames {
                requested: 100,
                below: 97,
                above: 105
            })
        );
        assert_eq!(
            validate_frames(1, DEFAULT_MAX_FRAMES),
            Err(VideoError::InvalidFrames {
                requested: 1,
                below: 9,
                above: 9
            })
        );
    }

    #[test]
    fn sizes_are_multiples_of_32_within_the_area() {
        for (w, h) in [(768, 512), (512, 768), (512, 512), (256, 256)] {
            assert_eq!(validate_size(w, h, DEFAULT_MAX_PIXELS), Ok(()), "{w}x{h}");
        }
        for (w, h) in [(800, 512), (768, 224), (1024, 512), (0, 512), (512, 0)] {
            assert_eq!(
                validate_size(w, h, DEFAULT_MAX_PIXELS),
                Err(VideoError::Invalid("size")),
                "{w}x{h}"
            );
        }
        assert_eq!(validate_size(1216, 704, 1216 * 704), Ok(()));
    }

    #[test]
    fn settings_check_their_own_maxima() {
        let mut s = LocalSettings::new(PathBuf::new());
        assert_eq!(s.check(), Ok(()));
        s.max_frames = 100;
        assert_eq!(s.check(), Err("max_frames"));
        s.max_frames = 257;
        assert_eq!(s.check(), Ok(()));
        s.max_pixels = 1000;
        assert_eq!(s.check(), Err("max_pixels"));
    }
}
