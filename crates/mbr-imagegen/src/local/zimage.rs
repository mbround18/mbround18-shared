//! Z-Image's top-level transformer, built from candle's public blocks without attention masks.
//!
//! candle 0.11.1's `ZImageTransformer2DModel::forward` always passes an attention mask (all
//! ones for the picture, and the caption's mask), and its CUDA attention falls back to the
//! slow, memory-hungry path whenever a mask is present. This generator never pads a caption
//! (one description per run), so every mask would be all ones: this mirror of `forward`
//! passes none, which lets fused attention run. The weights and the maths are otherwise
//! candle's; the same `VarBuilder` paths load the same tensors.
//!
//! TODO(upstream): candle `z_image` mask skip (`specs/022-imagegen-candle/upstream-candle.md`).
//! Once candle skips all-ones masks itself, this file becomes a call to its model.

use candle_core::{Module, Result, Tensor};
use candle_nn::{VarBuilder, linear};
use candle_transformers::models::with_tracing::RmsNorm;
use candle_transformers::models::z_image::Config;
use candle_transformers::models::z_image::transformer::{
    ADALN_EMBED_DIM, FinalLayer, RopeEmbedder, TimestepEmbedder, ZImageTransformerBlock,
    create_coordinate_grid, patchify, unpatchify,
};

/// Z-Image's denoising transformer.
#[derive(Debug, Clone)]
pub(crate) struct ZImage {
    t_embedder: TimestepEmbedder,
    cap_norm: RmsNorm,
    cap_linear: candle_nn::Linear,
    x_embedder: candle_nn::Linear,
    final_layer: FinalLayer,
    noise_refiner: Vec<ZImageTransformerBlock>,
    context_refiner: Vec<ZImageTransformerBlock>,
    layers: Vec<ZImageTransformerBlock>,
    rope: RopeEmbedder,
    cfg: Config,
}

impl ZImage {
    /// Loads the model; tensor names are candle's (`t_embedder`, `cap_embedder.0`, …).
    pub(crate) fn new(cfg: &Config, vb: &VarBuilder<'_>) -> Result<Self> {
        let adaln_dim = cfg.dim.min(ADALN_EMBED_DIM);
        let (p, fp) = (cfg.all_patch_size[0], cfg.all_f_patch_size[0]);
        let patch_dim = fp * p * p * cfg.in_channels;
        let blocks = |prefix: &str, n: usize, modulation: bool| -> Result<Vec<_>> {
            (0..n)
                .map(|i| ZImageTransformerBlock::new(cfg, modulation, vb.pp(prefix).pp(i)))
                .collect()
        };
        Ok(Self {
            t_embedder: TimestepEmbedder::new(adaln_dim, 1024, vb.pp("t_embedder"))?,
            cap_norm: RmsNorm::new(
                cfg.cap_feat_dim,
                cfg.norm_eps,
                vb.pp("cap_embedder").pp("0"),
            )?,
            cap_linear: linear(cfg.cap_feat_dim, cfg.dim, vb.pp("cap_embedder").pp("1"))?,
            x_embedder: linear(patch_dim, cfg.dim, vb.pp("all_x_embedder").pp("2-1"))?,
            final_layer: FinalLayer::new(cfg.dim, patch_dim, vb.pp("all_final_layer").pp("2-1"))?,
            noise_refiner: blocks("noise_refiner", cfg.n_refiner_layers, true)?,
            context_refiner: blocks("context_refiner", cfg.n_refiner_layers, false)?,
            layers: blocks("layers", cfg.n_layers, true)?,
            rope: RopeEmbedder::new(
                cfg.rope_theta,
                cfg.axes_dims.clone(),
                cfg.axes_lens.clone(),
                vb.device(),
                vb.dtype(),
            )?,
            cfg: cfg.clone(),
        })
    }

    /// The velocity for latents `x` (B, C, 1, H, W) at model time `t` (B,) given caption
    /// features `cap` (B, L, `cap_feat_dim`) with no padding.
    #[allow(clippy::many_single_char_names)] // the names follow the model's maths
    pub(crate) fn forward(&self, x: &Tensor, t: &Tensor, cap: &Tensor) -> Result<Tensor> {
        let device = x.device();
        let (_, _, f, h, w) = x.dims5()?;
        let (p, fp) = (self.cfg.all_patch_size[0], self.cfg.all_f_patch_size[0]);

        let adaln = self.t_embedder.forward(&(t * self.cfg.t_scale)?)?;

        let (patches, size) = patchify(x, p, fp)?;
        let mut x = patches.apply(&self.x_embedder)?;
        let img_len = x.dim(1)?;
        let text_len = cap.dim(1)?;

        let x_ids = create_coordinate_grid((f / fp, h / p, w / p), (text_len + 1, 0, 0), device)?;
        let (x_cos, x_sin) = self.rope.forward(&x_ids)?;
        let mut cap = self.cap_norm.forward(cap)?.apply(&self.cap_linear)?;
        let cap_ids = create_coordinate_grid((text_len, 1, 1), (1, 0, 0), device)?;
        let (cap_cos, cap_sin) = self.rope.forward(&cap_ids)?;

        for layer in &self.noise_refiner {
            x = layer.forward(&x, None, &x_cos, &x_sin, Some(&adaln))?;
        }
        for layer in &self.context_refiner {
            cap = layer.forward(&cap, None, &cap_cos, &cap_sin, None)?;
        }

        let mut unified = Tensor::cat(&[&x, &cap], 1)?;
        let ids = Tensor::cat(&[&x_ids, &cap_ids], 0)?;
        let (cos, sin) = self.rope.forward(&ids)?;
        for layer in &self.layers {
            unified = layer.forward(&unified, None, &cos, &sin, Some(&adaln))?;
        }

        let out = self
            .final_layer
            .forward(&unified.narrow(1, 0, img_len)?, &adaln)?;
        unpatchify(&out, size, p, fp, self.cfg.in_channels)
    }
}
