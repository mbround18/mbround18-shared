//! The LTX models the local adapter runs, and which [`VideoTier`] uses which (spec 026).
//!
//! | Tier | Model | Steps |
//! |---|---|---|
//! | [`Draft`](VideoTier::Draft) | 2B, bf16 | the builder's steps (7) |
//! | [`Preview`](VideoTier::Preview) | 13B, fp8 weights | [`PREVIEW_STEPS`] |
//! | [`Final`](VideoTier::Final) | 13B, fp8 weights | the builder's steps (7) |

use super::ltx::config::{Preset, ltxv_098_2b_distilled, ltxv_098_13b_distilled};
use super::ltx::vae::DecodeTiling;
use super::ltx::weights::WEIGHTS_FILE;
use crate::VideoTier;

/// The 2B model's name in [`VideoGeneratorInfo`](crate::VideoGeneratorInfo) and on clips.
pub const MODEL_2B: &str = "ltx-video-0.9.8-2b-distilled";
/// The 13B model's name in [`VideoGeneratorInfo`](crate::VideoGeneratorInfo) and on clips.
pub const MODEL_13B: &str = "ltx-video-0.9.8-13b-distilled";
/// The 13B's file in the model directory: Lightricks' official fp8 checkpoint
/// (`Lightricks/LTX-Video`, SHA-256 `111a3d07…`).
pub const WEIGHTS_FILE_13B: &str = "ltxv-13b-0.9.8-distilled-fp8.safetensors";
/// Denoising steps for [`VideoTier::Preview`]: the 13B with fewer steps from the same noise,
/// so a preview keeps its final's shot.
///
/// Measured in spike 025 at 768 × 512 and 121 frames:
/// about 40 s against the final's 61 s, and an SSIM against the final of 0.79–0.88 from a
/// still, 0.66–0.80 from a description alone. Fewer steps save little more, because decoding
/// costs the same at any step count.
pub const PREVIEW_STEPS: u32 = 4;
/// The 13B's largest clip area by default, in pixels: 768 × 512, measured on a 24 GB GPU.
pub const MAX_PIXELS_13B: u32 = 768 * 512;
/// The 13B's longest clip by default: 121 frames (about 5 s at 24 fps), measured on a 24 GB
/// GPU at 768 × 512.
pub const MAX_FRAMES_13B: u32 = 121;

/// One of the models the local adapter can run (internal; exposed for the crate's tests).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Variant {
    /// LTX-Video 0.9.8 2B distilled, bf16.
    Ltx2b,
    /// LTX-Video 0.9.8 13B distilled, fp8 block weights.
    Ltx13b,
}

impl Variant {
    /// The model that renders `tier`.
    pub(crate) const fn for_tier(tier: VideoTier) -> Self {
        match tier {
            VideoTier::Draft => Self::Ltx2b,
            VideoTier::Preview | VideoTier::Final => Self::Ltx13b,
        }
    }

    pub(crate) const fn model(self) -> &'static str {
        match self {
            Self::Ltx2b => MODEL_2B,
            Self::Ltx13b => MODEL_13B,
        }
    }

    /// The weights file, relative to the model directory.
    pub(crate) const fn weights_file(self) -> &'static str {
        match self {
            Self::Ltx2b => WEIGHTS_FILE,
            Self::Ltx13b => WEIGHTS_FILE_13B,
        }
    }

    /// How a missing weights file is named in [`LoadError::MissingFile`](super::LoadError).
    pub(crate) const fn missing_label(self) -> &'static str {
        match self {
            Self::Ltx2b => "transformer weights",
            Self::Ltx13b => "13B transformer weights",
        }
    }

    /// Short name in errors: `2B` or `13B`.
    pub(crate) const fn size(self) -> &'static str {
        match self {
            Self::Ltx2b => "2B",
            Self::Ltx13b => "13B",
        }
    }

    pub(crate) fn preset(self) -> Preset {
        match self {
            Self::Ltx2b => ltxv_098_2b_distilled(),
            Self::Ltx13b => ltxv_098_13b_distilled(),
        }
    }

    /// Decode tiles: the 13B keeps its transformer resident during decode, so it decodes in
    /// smaller pieces (measured in spike 025: the 2B's tiles run out of memory on 24 GB).
    pub(crate) fn tiling(self) -> DecodeTiling {
        match self {
            Self::Ltx2b => DecodeTiling::default(),
            Self::Ltx13b => DecodeTiling {
                tile: 12,
                overlap: 2,
                chunk: 4,
                stride: 3,
            },
        }
    }

    /// The limits for this model given the builder's: the 2B uses them as set; the 13B is
    /// capped at what was measured to fit.
    pub(crate) const fn limits(self, max_pixels: u32, max_frames: u32) -> (u32, u32) {
        match self {
            Self::Ltx2b => (max_pixels, max_frames),
            Self::Ltx13b => (
                min(max_pixels, MAX_PIXELS_13B),
                min(max_frames, MAX_FRAMES_13B),
            ),
        }
    }
}

const fn min(a: u32, b: u32) -> u32 {
    if a < b { a } else { b }
}

/// Denoising steps for `tier`, given the builder's step count.
pub(crate) const fn steps_for(tier: VideoTier, configured: u32) -> u32 {
    match tier {
        VideoTier::Preview => min(PREVIEW_STEPS, configured),
        VideoTier::Draft | VideoTier::Final => configured,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_map_to_models_and_steps() {
        assert_eq!(Variant::for_tier(VideoTier::Draft), Variant::Ltx2b);
        assert_eq!(Variant::for_tier(VideoTier::Preview), Variant::Ltx13b);
        assert_eq!(Variant::for_tier(VideoTier::Final), Variant::Ltx13b);
        assert_eq!(steps_for(VideoTier::Draft, 7), 7);
        assert_eq!(steps_for(VideoTier::Final, 7), 7);
        assert_eq!(steps_for(VideoTier::Preview, 7), PREVIEW_STEPS);
        const { assert!(PREVIEW_STEPS < 7) };
        // A preview is never slower than its final.
        assert_eq!(steps_for(VideoTier::Preview, 2), 2);
    }

    #[test]
    fn the_13b_is_capped_at_what_fits_and_the_2b_is_not() {
        assert_eq!(Variant::Ltx2b.limits(1 << 20, 265), (1 << 20, 265));
        assert_eq!(
            Variant::Ltx13b.limits(1 << 20, 265),
            (MAX_PIXELS_13B, MAX_FRAMES_13B)
        );
        assert_eq!(Variant::Ltx13b.limits(256 * 256, 97), (256 * 256, 97));
    }

    #[test]
    fn each_model_names_its_own_file_and_model() {
        assert_eq!(Variant::Ltx2b.weights_file(), WEIGHTS_FILE);
        assert_eq!(Variant::Ltx13b.weights_file(), WEIGHTS_FILE_13B);
        assert_ne!(Variant::Ltx2b.model(), Variant::Ltx13b.model());
        assert!(Variant::Ltx13b.tiling().tile < Variant::Ltx2b.tiling().tile);
    }
}
