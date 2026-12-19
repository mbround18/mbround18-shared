//! Clip length as a duration, and looping by cross-fade (spec 024). Pure and dependency-free:
//! every adapter uses it the same way.

use std::time::Duration;

use crate::VideoError;

const NANOS: u128 = 1_000_000_000;

/// How many frames a request needs, from [`VideoRequest::plan`](crate::VideoRequest::plan).
///
/// An adapter makes at least [`make_at_least`](Self::make_at_least) frames (rounding up to its
/// own frame rule unless [`strict`](Self::strict)), cross-fades the last
/// [`crossfade`](Self::crossfade) of them into the first with [`crossfade_loop`], and returns
/// [`result_frames`](Self::result_frames) frames, at least [`keep`](Self::keep).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClipPlan {
    /// Frames the result must have at least: the duration at the request's frame rate, or its
    /// frame count.
    pub keep: u32,
    /// Frames blended into the start and dropped; 0 without a loop.
    pub crossfade: u32,
    /// `keep + crossfade`: the fewest frames to make.
    pub make_at_least: u32,
    /// Neither a duration nor a loop was asked for: make exactly `keep` frames, as before
    /// spec 024, and refuse a count the adapter does not make.
    pub strict: bool,
}

impl ClipPlan {
    /// Frames left after the cross-fade when `made` frames were made.
    #[must_use]
    pub const fn result_frames(&self, made: u32) -> u32 {
        made.saturating_sub(self.crossfade)
    }

    /// Works out the plan; see [`VideoRequest::plan`](crate::VideoRequest::plan).
    pub(crate) fn new(
        frames: u32,
        fps: u32,
        duration: Option<Duration>,
        crossfade: Option<Duration>,
    ) -> Result<Self, VideoError> {
        let keep = match duration {
            None => frames,
            Some(d) if d.is_zero() => return Err(VideoError::Invalid("duration")),
            // ceil(d × fps), exactly, in nanoseconds.
            Some(d) => u32::try_from((d.as_nanos() * u128::from(fps)).div_ceil(NANOS))
                .map_err(|_| VideoError::Invalid("duration"))?,
        };
        let fade = match crossfade {
            None => 0,
            Some(c) => {
                // round(c × fps); under half a frame is no cross-fade at all.
                let n = (c.as_nanos() * u128::from(fps) + NANOS / 2) / NANOS;
                match u32::try_from(n) {
                    Ok(n) if n > 0 => n,
                    _ => return Err(VideoError::Invalid("loop")),
                }
            }
        };
        let make_at_least = keep
            .checked_add(fade)
            .ok_or(VideoError::Invalid("duration"))?;
        if u64::from(fade) * 2 > u64::from(make_at_least) {
            return Err(VideoError::Invalid("loop"));
        }
        Ok(Self {
            keep,
            crossfade: fade,
            make_at_least,
            strict: duration.is_none() && crossfade.is_none(),
        })
    }
}

/// Makes `frames` loop: the last `crossfade` frames are blended into the first `crossfade`
/// and dropped, so the result's last frame runs into its first.
///
/// Result frame `i < N` is `round(src[i]·w + src[n−N+i]·(1−w))` with `w = (i+1)/(N+1)`; the
/// rest are copied. Frames are any byte layout of equal length (RGB8 here). `crossfade` is
/// capped at half the frames; 0 returns them unchanged. Deterministic on every target.
#[must_use]
pub fn crossfade_loop<F: AsRef<[u8]>>(frames: &[F], crossfade: usize) -> Vec<Vec<u8>> {
    let n = frames.len();
    let fade = crossfade.min(n / 2);
    let mut out: Vec<Vec<u8>> = frames[..n - fade]
        .iter()
        .map(|f| f.as_ref().to_vec())
        .collect();
    for (i, frame) in out.iter_mut().take(fade).enumerate() {
        #[allow(clippy::cast_precision_loss)] // frame counts are far below 2^24
        let w = (i + 1) as f32 / (fade + 1) as f32;
        let tail = frames[n - fade + i].as_ref();
        for (px, &t) in frame.iter_mut().zip(tail) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            // a weighted mean of two bytes, rounded: always within 0..=255
            {
                *px = f32::from(*px).mul_add(w, f32::from(t) * (1.0 - w)).round() as u8;
            }
        }
    }
    out
}
