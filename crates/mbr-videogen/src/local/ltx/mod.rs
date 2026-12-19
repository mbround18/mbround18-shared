// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (latent packing from src/models/ltx_video/t2v_pipeline.rs).

//! LTX-Video 0.9.8 2B distilled, adapted from candle-video onto crates.io candle.
//!
//! Hidden from the docs: this is the crate's internal model code, public only so the CPU
//! tests can reach it. The pieces:
//!
//! - [`weights::ModelFiles`] finds the files and builds everything:
//!   [`weights::ModelFiles::load_models`] (transformer + VAE on a device) and
//!   [`weights::ModelFiles::load_text_encoder`] (T5 + tokenizer on the CPU);
//! - [`transformer::Transformer::forward`] predicts the velocity of packed latent tokens;
//! - [`scheduler::Scheduler`] steps through the distilled sigmas;
//! - [`vae::Vae`] encodes a picture to a latent frame and decodes latents, whole or tiled.

pub mod config;
pub mod scheduler;
pub mod t5;
pub mod transformer;
pub mod vae;
pub mod weights;

use candle_core::{Result, Tensor};

/// A latent grid: `frames × height × width` with `channels` channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatentShape {
    /// Channels (128).
    pub channels: usize,
    /// Latent frames: `(frames − 1) / 8 + 1`.
    pub frames: usize,
    /// Latent rows: `height / 32`.
    pub height: usize,
    /// Latent columns: `width / 32`.
    pub width: usize,
}

impl LatentShape {
    /// The grid for a `width × height` clip of `frames` frames (sides multiples of 32,
    /// `frames = 8k + 1`; other values round down).
    #[must_use]
    pub const fn for_video(channels: usize, width: usize, height: usize, frames: usize) -> Self {
        Self {
            channels,
            frames: frames.saturating_sub(1) / 8 + 1,
            height: height / 32,
            width: width / 32,
        }
    }

    /// Tokens: `frames · height · width`.
    #[must_use]
    pub const fn tokens(&self) -> usize {
        self.frames * self.height * self.width
    }

    /// Tokens of one latent frame: `height · width` (frame 0's tokens come first).
    #[must_use]
    pub const fn tokens_per_frame(&self) -> usize {
        self.height * self.width
    }

    /// `(frames, height, width)`.
    #[must_use]
    pub const fn grid(&self) -> (usize, usize, usize) {
        (self.frames, self.height, self.width)
    }
}

/// `[B, C, F, H, W]` → `[B, F·H·W, C]` (patch size 1: frame-major token order).
///
/// # Errors
/// Not rank 5.
#[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
pub fn pack_latents(latents: &Tensor) -> Result<Tensor> {
    let (b, c, f, h, w) = latents.dims5()?;
    latents
        .reshape((b, c, f * h * w))?
        .transpose(1, 2)?
        .contiguous()
}

/// `[B, F·H·W, C]` → `[B, C, F, H, W]`, the inverse of [`pack_latents`].
///
/// # Errors
/// Shapes that do not match `shape`.
pub fn unpack_latents(tokens: &Tensor, shape: LatentShape) -> Result<Tensor> {
    let (b, n, c) = tokens.dims3()?;
    if n != shape.tokens() {
        candle_core::bail!("expected {} tokens, got {n}", shape.tokens());
    }
    tokens
        .transpose(1, 2)?
        .contiguous()?
        .reshape((b, c, shape.frames, shape.height, shape.width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use candle_core::Device;

    #[test]
    fn spike_sizes() {
        let s = LatentShape::for_video(128, 768, 512, 97);
        assert_eq!((s.width, s.height, s.frames), (24, 16, 13));
        assert_eq!(s.tokens(), 4992);
    }

    #[test]
    fn pack_round_trips() -> Result<()> {
        let x =
            Tensor::arange(0_f32, 2.0 * 3.0 * 2.0 * 2.0, &Device::Cpu)?.reshape((1, 2, 3, 2, 2))?;
        let shape = LatentShape {
            channels: 2,
            frames: 3,
            height: 2,
            width: 2,
        };
        let p = pack_latents(&x)?;
        assert_eq!(p.dims3()?, (1, 12, 2));
        let d = (unpack_latents(&p, shape)? - x)?
            .abs()?
            .sum_all()?
            .to_scalar::<f32>()?;
        assert!(d < 1e-6);
        Ok(())
    }
}
