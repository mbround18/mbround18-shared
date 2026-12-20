// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/configs.rs, plus the config structs of ltx_transformer.rs and vae.rs).

//! The LTX-Video 0.9.8 2B distilled preset: model shapes, VAE layout and sampling constants.
//!
//! Only this preset is kept. Values follow candle-video's `v0_9_8_distilled_2b()` and the
//! reference `configs/ltxv-2b-0.9.8-distilled.yaml` (first pass).

/// Transformer shapes.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformerConfig {
    /// Latent channels in (128).
    pub in_channels: usize,
    /// Latent channels out (128).
    pub out_channels: usize,
    /// Attention heads (32).
    pub num_attention_heads: usize,
    /// Width of one head (64); the model width is heads × head width (2048).
    pub attention_head_dim: usize,
    /// Width the caption is projected to for cross-attention; equals the model width.
    pub cross_attention_dim: usize,
    /// Transformer blocks (28).
    pub num_layers: usize,
    /// Epsilon of the blocks' parameter-free RMS norms.
    pub norm_eps: f64,
    /// Width of the text encoder output (T5-XXL: 4096).
    pub caption_channels: usize,
}

impl TransformerConfig {
    /// Model width: heads × head width.
    #[must_use]
    pub const fn inner_dim(&self) -> usize {
        self.num_attention_heads * self.attention_head_dim
    }
}

/// How an encoder block halves its input (pixel unshuffle with a residual mean).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownsampleType {
    /// Height and width (stride 1, 2, 2).
    Spatial,
    /// Time (stride 2, 1, 1).
    Temporal,
    /// Time, height and width (stride 2, 2, 2).
    Spatiotemporal,
}

impl DownsampleType {
    /// Stride as (time, height, width).
    #[must_use]
    pub const fn stride(self) -> (usize, usize, usize) {
        match self {
            Self::Spatial => (1, 2, 2),
            Self::Temporal => (2, 1, 1),
            Self::Spatiotemporal => (2, 2, 2),
        }
    }
}

/// VAE shapes (the 0.9.5+ "OURS" VAE with timestep-conditioned decoder).
#[derive(Debug, Clone, PartialEq)]
pub struct VaeConfig {
    /// Picture channels (RGB: 3).
    pub in_channels: usize,
    /// Output channels (RGB: 3).
    pub out_channels: usize,
    /// Latent channels (128).
    pub latent_channels: usize,
    /// Encoder widths, one per stage; the last is the mid block's.
    pub block_out_channels: Vec<usize>,
    /// Decoder widths before reversal (`[256, 512, 1024]`).
    pub decoder_block_out_channels: Vec<usize>,
    /// Encoder resnets per stage; the last entry is the mid block's.
    pub layers_per_block: Vec<usize>,
    /// Decoder resnets: the mid block first, then each up block (after reversal).
    pub decoder_layers_per_block: Vec<usize>,
    /// Encoder downsampling per stage.
    pub downsample_types: Vec<DownsampleType>,
    /// Upsampler residual per decoder up block (before reversal).
    pub decoder_upsample_residual: Vec<bool>,
    /// Channel factor per decoder up block (before reversal).
    pub decoder_upsample_factor: Vec<usize>,
    /// Spatial patch folded into channels at the ends (4).
    pub patch_size: usize,
    /// Spatial compression, latent to pixels (32).
    pub spatial_compression_ratio: usize,
    /// Temporal compression, latent to frames (8).
    pub temporal_compression_ratio: usize,
    /// Encoder convolutions pad time on the left only.
    pub encoder_causal: bool,
    /// Decoder convolutions pad time on the left only.
    pub decoder_causal: bool,
    /// Latent scaling factor used with the per-channel statistics (1.0).
    pub scaling_factor: f64,
}

/// The sampling constants of the distilled preset.
#[derive(Debug, Clone, PartialEq)]
pub struct SamplingConfig {
    /// The first pass's sigmas from the reference config; the scheduler stretches them so
    /// the last lands at `shift_terminal`, giving model timesteps 1000, 979, 959, 938, 918,
    /// 703, 99.
    pub sigmas: Vec<f32>,
    /// The scheduler's terminal shift (0.1).
    pub shift_terminal: f32,
    /// Training timesteps (1000): sigma × this is the model's timestep.
    pub num_train_timesteps: usize,
    /// Timestep handed to the VAE decoder (0.05).
    pub decode_timestep: f32,
    /// Noise mixed into the latents before decoding: `(1 - s) · z + s · noise` (0.025).
    pub decode_noise_scale: f32,
    /// Noise on the conditioning image's latents for image→video, scaled by `t²` with `t` in
    /// [0, 1] (reference `inference.py` default 0.15; the 0.9.8 distilled YAML and
    /// candle-video do not set it).
    pub image_cond_noise_scale: f32,
    /// Longest description in T5 tokens.
    pub max_sequence_length: usize,
}

/// The whole preset.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    /// Transformer shapes.
    pub transformer: TransformerConfig,
    /// VAE shapes.
    pub vae: VaeConfig,
    /// Sampling constants.
    pub sampling: SamplingConfig,
}

/// LTX-Video 0.9.8 2B distilled (`ltxv-2b-0.9.8-distilled.yaml`, first pass).
#[must_use]
pub fn ltxv_098_2b_distilled() -> Preset {
    Preset {
        transformer: TransformerConfig {
            in_channels: 128,
            out_channels: 128,
            num_attention_heads: 32,
            attention_head_dim: 64,
            cross_attention_dim: 2048,
            num_layers: 28,
            norm_eps: 1e-6,
            caption_channels: 4096,
        },
        vae: VaeConfig {
            in_channels: 3,
            out_channels: 3,
            latent_channels: 128,
            block_out_channels: vec![128, 256, 512, 1024, 2048],
            decoder_block_out_channels: vec![256, 512, 1024],
            layers_per_block: vec![4, 6, 6, 2, 2],
            decoder_layers_per_block: vec![5, 5, 5, 5],
            downsample_types: vec![
                DownsampleType::Spatial,
                DownsampleType::Temporal,
                DownsampleType::Spatiotemporal,
                DownsampleType::Spatiotemporal,
            ],
            decoder_upsample_residual: vec![true, true, true],
            decoder_upsample_factor: vec![2, 2, 2],
            patch_size: 4,
            spatial_compression_ratio: 32,
            temporal_compression_ratio: 8,
            encoder_causal: true,
            decoder_causal: false,
            scaling_factor: 1.0,
        },
        sampling: SamplingConfig {
            sigmas: vec![1.0, 0.9937, 0.9875, 0.9812, 0.9750, 0.9094, 0.7250],
            shift_terminal: 0.1,
            num_train_timesteps: 1000,
            decode_timestep: 0.05,
            decode_noise_scale: 0.025,
            image_cond_noise_scale: 0.15,
            max_sequence_length: 128,
        },
    }
}

/// A toy preset for CPU smoke tests: the real layout (compression 32 × 8, the same block
/// kinds) with 2 transformer layers and narrow widths, so it builds from random weights in
/// milliseconds. Not a model.
#[doc(hidden)]
#[must_use]
pub fn toy() -> Preset {
    let mut p = ltxv_098_2b_distilled();
    p.transformer = TransformerConfig {
        in_channels: 16,
        out_channels: 16,
        num_attention_heads: 2,
        attention_head_dim: 16,
        cross_attention_dim: 32,
        num_layers: 2,
        norm_eps: 1e-6,
        caption_channels: 24,
    };
    p.vae.latent_channels = 16;
    p.vae.block_out_channels = vec![8, 16, 32, 64, 128];
    p.vae.decoder_block_out_channels = vec![16, 32, 64];
    p.vae.layers_per_block = vec![1, 1, 1, 1, 1];
    p.vae.decoder_layers_per_block = vec![1, 1, 1, 1];
    p
}

/// LTX-Video 0.9.8 13B distilled (`ltxv-13b-0.9.8-distilled.yaml`, first pass): the 2B's VAE
/// and sampling, with a 48-block transformer 4096 wide (32 heads of 128).
#[must_use]
pub fn ltxv_098_13b_distilled() -> Preset {
    let mut p = ltxv_098_2b_distilled();
    p.transformer.attention_head_dim = 128;
    p.transformer.cross_attention_dim = 4096;
    p.transformer.num_layers = 48;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_13b_differs_from_the_2b_only_in_the_transformer_size() {
        let big = ltxv_098_13b_distilled();
        assert_eq!(big.transformer.inner_dim(), 4096);
        assert_eq!(big.transformer.cross_attention_dim, 4096);
        assert_eq!(big.transformer.num_layers, 48);
        let mut back = big;
        let small = ltxv_098_2b_distilled();
        back.transformer.attention_head_dim = small.transformer.attention_head_dim;
        back.transformer.cross_attention_dim = small.transformer.cross_attention_dim;
        back.transformer.num_layers = small.transformer.num_layers;
        assert_eq!(back, small);
    }

    #[test]
    fn preset_matches_the_reference() {
        let p = ltxv_098_2b_distilled();
        assert_eq!(p.transformer.inner_dim(), 2048);
        assert_eq!(p.transformer.num_layers, 28);
        assert_eq!(p.vae.latent_channels, p.transformer.in_channels);
        assert_eq!(p.sampling.sigmas.len(), 7);
        assert!((p.sampling.decode_timestep - 0.05).abs() < f32::EPSILON);
        assert!((p.sampling.decode_noise_scale - 0.025).abs() < f32::EPSILON);
    }

    #[test]
    fn toy_keeps_the_layout() {
        let t = toy();
        assert_eq!(t.transformer.inner_dim(), t.transformer.cross_attention_dim);
        assert_eq!(t.vae.latent_channels, t.transformer.in_channels);
        assert_eq!(t.vae.block_out_channels.len(), 5);
    }
}
