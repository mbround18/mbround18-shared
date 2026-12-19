// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/vae.rs, itself a port of diffusers' autoencoder_kl_ltx.py).

//! The LTX-Video VAE (`AutoencoderKLLTXVideo`, 0.9.5+ layout): a causal 3-D encoder that
//! turns pictures into latents, and a timestep-conditioned decoder, decoded whole or in
//! tiles over space and time.
//!
//! Changes from candle-video: only the blocks the 0.9.8 preset uses (pixel-unshuffle
//! downsamplers, residual upsamplers, no noise injection, no quant convs, no shortcut
//! convs); the encoder's mid block has `layers_per_block[-1]` resnets as in diffusers (the
//! spike had one fewer); missing tensors are errors instead of silent fallbacks; and tiling is
//! a pure layout ([`DecodeTiling::plan`]) blended with normalised weights, with each chunk
//! after the first dropping its leading frame so chunks line up with the causal latent grid.

use std::ops::ControlFlow;

use candle_core::{DType, IndexOp, Module, Result, Tensor};
use candle_nn::{Conv2d, Conv2dConfig, Linear, RmsNorm, VarBuilder, linear};
use mbr_imagegen::local::parts::TileLayout;

use super::config::{DownsampleType, VaeConfig};
use super::transformer::timestep_features;

/// Epsilon of the VAE's parameter-free RMS norms.
const NORM_EPS: f64 = 1e-8;

/// Parameter-free RMS norm over the channel axis of `[B, C, T, H, W]`.
fn rms_channels(x: &Tensor) -> Result<Tensor> {
    let c = x.dim(1)?;
    let norm = RmsNorm::new(Tensor::ones(c, x.dtype(), x.device())?, NORM_EPS);
    x.permute((0, 2, 3, 4, 1))?
        .apply(&norm)?
        .permute((0, 4, 1, 2, 3))
}

/// A 3-D convolution built from one 2-D convolution per temporal tap, with replicate
/// padding in time (left only when causal) and zero padding in space. Stride 1.
#[derive(Debug, Clone)]
struct CausalConv3d {
    taps: Vec<Conv2d>,
    bias: Tensor,
    causal: bool,
}

impl CausalConv3d {
    fn new(cin: usize, cout: usize, k: usize, causal: bool, vb: &VarBuilder) -> Result<Self> {
        let vb = vb.pp("conv");
        let w = vb.get((cout, cin, k, k, k), "weight")?;
        let bias = vb.get(cout, "bias")?;
        let cfg = Conv2dConfig {
            padding: k / 2,
            ..Default::default()
        };
        let taps = (0..k)
            .map(|t| {
                Ok(Conv2d::new(
                    w.i((.., .., t, .., ..))?.contiguous()?,
                    None,
                    cfg,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { taps, bias, causal })
    }

    fn dtype(&self) -> DType {
        self.bias.dtype()
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let kt = self.taps.len();
        let t = x.dim(2)?;
        let x = if kt > 1 {
            let first = x.i((.., .., 0..1, .., ..))?;
            if self.causal {
                Tensor::cat(&[&first.repeat((1, 1, kt - 1, 1, 1))?, x], 2)?
            } else {
                let half = (kt - 1) / 2;
                let last = x.i((.., .., t - 1..t, .., ..))?;
                Tensor::cat(
                    &[
                        &first.repeat((1, 1, half, 1, 1))?,
                        x,
                        &last.repeat((1, 1, half, 1, 1))?,
                    ],
                    2,
                )?
            }
        } else {
            x.clone()
        };
        let t_out = x.dim(2)? + 1 - kt;
        let mut ys = Vec::with_capacity(t_out);
        for to in 0..t_out {
            let mut acc = x.i((.., .., to, .., ..))?.apply(&self.taps[0])?;
            for (ki, tap) in self.taps.iter().enumerate().skip(1) {
                acc = (acc + x.i((.., .., to + ki, .., ..))?.apply(tap)?)?;
            }
            ys.push(acc.unsqueeze(2)?);
        }
        let c = self.bias.dim(0)?;
        Tensor::cat(&ys, 2)?.broadcast_add(&self.bias.reshape((1, c, 1, 1, 1))?)
    }
}

/// `[B, C, T·st, H·sh, W·sw]` → `[B, C·st·sh·sw, T, H, W]` (pixel unshuffle).
#[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
fn unshuffle(x: &Tensor, (st, sh, sw): (usize, usize, usize)) -> Result<Tensor> {
    let (b, c, t, h, w) = x.dims5()?;
    let (t, h, w) = (t / st, h / sh, w / sw);
    x.reshape(&[b, c, t, st, h, sh, w, sw][..])?
        .permute(vec![0, 1, 3, 5, 7, 2, 4, 6])?
        .contiguous()?
        .reshape((b, c * st * sh * sw, t, h, w))
}

/// `[B, C·st·sh·sw, T, H, W]` → `[B, C, T·st, H·sh, W·sw]` (pixel shuffle).
#[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
fn shuffle(x: &Tensor, (st, sh, sw): (usize, usize, usize)) -> Result<Tensor> {
    let (b, c, t, h, w) = x.dims5()?;
    let c = c / (st * sh * sw);
    x.reshape(&[b, c, st, sh, sw, t, h, w][..])?
        .permute(vec![0, 1, 5, 2, 6, 3, 7, 4])?
        .contiguous()?
        .reshape((b, c, t * st, h * sh, w * sw))
}

/// Pixel-unshuffle downsampler with a grouped-mean residual.
#[derive(Debug, Clone)]
struct Downsampler {
    stride: (usize, usize, usize),
    group_size: usize,
    conv: CausalConv3d,
}

impl Downsampler {
    fn new(
        cin: usize,
        cout: usize,
        kind: DownsampleType,
        causal: bool,
        vb: &VarBuilder,
    ) -> Result<Self> {
        let stride = kind.stride();
        let prod = stride.0 * stride.1 * stride.2;
        Ok(Self {
            stride,
            group_size: cin * prod / cout,
            conv: CausalConv3d::new(cin, cout / prod, 3, causal, &vb.pp("conv"))?,
        })
    }

    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let st = self.stride.0;
        let x = if st > 1 {
            Tensor::cat(&[&x.i((.., .., ..st - 1, .., ..))?, x], 2)?
        } else {
            x.clone()
        };
        let r = unshuffle(&x, self.stride)?;
        let (b, c, t, h, w) = r.dims5()?;
        let r = r
            .reshape(&[b, c / self.group_size, self.group_size, t, h, w][..])?
            .mean(2)?;
        unshuffle(&self.conv.forward(&x)?, self.stride)? + r
    }
}

/// Residual block: norm, (scale/shift), `SiLU`, conv, twice. Input and output widths match.
#[derive(Debug, Clone)]
struct ResnetBlock {
    conv1: CausalConv3d,
    conv2: CausalConv3d,
    /// `[4, C]` when timestep-conditioned.
    scale_shift_table: Option<Tensor>,
}

impl ResnetBlock {
    fn new(c: usize, causal: bool, conditioned: bool, vb: &VarBuilder) -> Result<Self> {
        Ok(Self {
            conv1: CausalConv3d::new(c, c, 3, causal, &vb.pp("conv1"))?,
            conv2: CausalConv3d::new(c, c, 3, causal, &vb.pp("conv2"))?,
            scale_shift_table: if conditioned {
                Some(vb.get((4, c), "scale_shift_table")?)
            } else {
                None
            },
        })
    }

    /// `temb`: `[B, 4·C]` from the block's time embedder.
    fn forward(&self, x: &Tensor, temb: Option<&Tensor>) -> Result<Tensor> {
        let ss = match (&self.scale_shift_table, temb) {
            (Some(tbl), Some(t)) => {
                let (b, c) = (t.dim(0)?, tbl.dim(1)?);
                let ada = t
                    .reshape((b, 4, c))?
                    .broadcast_add(&tbl.unsqueeze(0)?)?
                    .reshape((b, 4, c, 1, 1, 1))?;
                Some(ada)
            }
            _ => None,
        };
        let mod_ = |h: Tensor, stage: usize| -> Result<Tensor> {
            match &ss {
                Some(ada) => {
                    let shift = ada.i((.., stage * 2))?;
                    let scale = ada.i((.., stage * 2 + 1))?;
                    h.broadcast_mul(&(scale + 1.0)?)?.broadcast_add(&shift)
                }
                None => Ok(h),
            }
        };
        let h = mod_(rms_channels(x)?, 0)?.silu()?;
        let h = self.conv1.forward(&h)?;
        let h = mod_(rms_channels(&h)?, 1)?.silu()?;
        self.conv2.forward(&h)? + x
    }
}

/// `timestep_embedder`: sinusoid(256) → linear → `SiLU` → linear.
#[derive(Debug, Clone)]
struct TimeEmbedder {
    linear_1: Linear,
    linear_2: Linear,
}

impl TimeEmbedder {
    fn new(dim: usize, vb: &VarBuilder) -> Result<Self> {
        let vb = vb.pp("timestep_embedder");
        Ok(Self {
            linear_1: linear(256, dim, vb.pp("linear_1"))?,
            linear_2: linear(dim, dim, vb.pp("linear_2"))?,
        })
    }

    /// `t`: `[B]` → `[B, dim]`.
    fn forward(&self, t: &Tensor, dtype: DType) -> Result<Tensor> {
        let f = timestep_features(t, 256)?.to_dtype(dtype)?;
        self.linear_2.forward(&self.linear_1.forward(&f)?.silu()?)
    }
}

/// Resnets with an optional shared time embedder (decoder mid block, or encoder stages).
#[derive(Debug, Clone)]
struct ResnetStack {
    resnets: Vec<ResnetBlock>,
    time_embedder: Option<TimeEmbedder>,
}

impl ResnetStack {
    fn new(c: usize, n: usize, causal: bool, conditioned: bool, vb: &VarBuilder) -> Result<Self> {
        Ok(Self {
            resnets: (0..n)
                .map(|i| ResnetBlock::new(c, causal, conditioned, &vb.pp("resnets").pp(i)))
                .collect::<Result<_>>()?,
            time_embedder: if conditioned {
                Some(TimeEmbedder::new(4 * c, &vb.pp("time_embedder"))?)
            } else {
                None
            },
        })
    }

    fn forward(&self, x: &Tensor, temb: Option<&Tensor>) -> Result<Tensor> {
        let proj = match (&self.time_embedder, temb) {
            (Some(te), Some(t)) => Some(te.forward(t, x.dtype())?),
            _ => None,
        };
        let mut h = x.clone();
        for r in &self.resnets {
            h = r.forward(&h, proj.as_ref())?;
        }
        Ok(h)
    }
}

/// Depth-to-space upsampler (2 × 2 × 2) with a residual, dropping the first frame.
#[derive(Debug, Clone)]
struct Upsampler {
    residual: bool,
    channel_repeats: usize,
    conv: CausalConv3d,
}

impl Upsampler {
    const STRIDE: (usize, usize, usize) = (2, 2, 2);

    fn new(cin: usize, cout: usize, residual: bool, causal: bool, vb: &VarBuilder) -> Result<Self> {
        let conv_out = cout * 8;
        Ok(Self {
            residual,
            channel_repeats: conv_out / cin,
            conv: CausalConv3d::new(cin, conv_out, 3, causal, &vb.pp("conv"))?,
        })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let h = shuffle(&self.conv.forward(x)?, Self::STRIDE)?;
        let h = h.i((.., .., 1.., .., ..))?;
        if self.residual {
            let r = shuffle(x, Self::STRIDE)?;
            let r = if self.channel_repeats > 1 {
                r.repeat((1, self.channel_repeats, 1, 1, 1))?
            } else {
                r
            };
            h + r.i((.., .., 1.., .., ..))?
        } else {
            Ok(h)
        }
    }
}

/// Decoder up block: upsampler, then conditioned resnets.
#[derive(Debug, Clone)]
struct UpBlock {
    upsampler: Upsampler,
    stack: ResnetStack,
}

/// Picture → latent moments.
#[derive(Debug, Clone)]
struct Encoder {
    patch: usize,
    conv_in: CausalConv3d,
    stages: Vec<(ResnetStack, Downsampler)>,
    mid: ResnetStack,
    conv_out: CausalConv3d,
}

impl Encoder {
    fn new(cfg: &VaeConfig, vb: &VarBuilder) -> Result<Self> {
        let boc = &cfg.block_out_channels;
        let causal = cfg.encoder_causal;
        let n = boc.len() - 1;
        if cfg.downsample_types.len() != n || cfg.layers_per_block.len() != boc.len() {
            candle_core::bail!("VAE config: one downsampler and layer count per stage");
        }
        let mut stages = Vec::with_capacity(n);
        for i in 0..n {
            let vbi = vb.pp("down_blocks").pp(i);
            stages.push((
                ResnetStack::new(boc[i], cfg.layers_per_block[i], causal, false, &vbi)?,
                Downsampler::new(
                    boc[i],
                    boc[i + 1],
                    cfg.downsample_types[i],
                    causal,
                    &vbi.pp("downsamplers").pp(0),
                )?,
            ));
        }
        let top = boc[n];
        Ok(Self {
            patch: cfg.patch_size,
            conv_in: CausalConv3d::new(
                cfg.in_channels * cfg.patch_size * cfg.patch_size,
                boc[0],
                3,
                causal,
                &vb.pp("conv_in"),
            )?,
            stages,
            mid: ResnetStack::new(
                top,
                cfg.layers_per_block[n],
                causal,
                false,
                &vb.pp("mid_block"),
            )?,
            conv_out: CausalConv3d::new(
                top,
                cfg.latent_channels + 1,
                3,
                causal,
                &vb.pp("conv_out"),
            )?,
        })
    }

    /// `[B, 3, F, H, W]` → `[B, 2·latent, F', H', W']` (mean, then a repeated log-variance).
    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let p = self.patch;
        let (b, c, f, h, w) = x.dims5()?;
        if h % p != 0 || w % p != 0 {
            candle_core::bail!("picture size must be a multiple of the patch size");
        }
        let x = x
            .reshape(&[b, c, f, 1, h / p, p, w / p, p][..])?
            .permute(vec![0, 1, 3, 7, 5, 2, 4, 6])?
            .contiguous()?
            .reshape((b, c * p * p, f, h / p, w / p))?;
        let mut h = self.conv_in.forward(&x)?;
        for (stack, down) in &self.stages {
            h = down.forward(&stack.forward(&h, None)?)?;
        }
        h = self.mid.forward(&h, None)?;
        let h = self.conv_out.forward(&rms_channels(&h)?.silu()?)?;
        let ch = h.dim(1)?;
        let last = h.i((.., ch - 1..ch, .., .., ..))?;
        Tensor::cat(&[&h, &last.repeat((1, ch - 2, 1, 1, 1))?], 1)
    }
}

/// Latent → pixels, conditioned on a decode timestep.
#[derive(Debug, Clone)]
struct Decoder {
    patch: usize,
    conv_in: CausalConv3d,
    mid: ResnetStack,
    up: Vec<UpBlock>,
    conv_out: CausalConv3d,
    time_embedder: TimeEmbedder,
    scale_shift_table: Tensor,
    timestep_scale_multiplier: Tensor,
}

impl Decoder {
    fn new(cfg: &VaeConfig, vb: &VarBuilder) -> Result<Self> {
        let causal = cfg.decoder_causal;
        let boc: Vec<usize> = cfg
            .decoder_block_out_channels
            .iter()
            .rev()
            .copied()
            .collect();
        let lpb: Vec<usize> = cfg.decoder_layers_per_block.iter().rev().copied().collect();
        let res: Vec<bool> = cfg
            .decoder_upsample_residual
            .iter()
            .rev()
            .copied()
            .collect();
        let fac: Vec<usize> = cfg.decoder_upsample_factor.iter().rev().copied().collect();
        if lpb.len() != boc.len() + 1 || res.len() != boc.len() || fac.len() != boc.len() {
            candle_core::bail!("VAE config: decoder lists disagree");
        }
        let mut up = Vec::with_capacity(boc.len());
        let mut current = boc[0];
        for i in 0..boc.len() {
            let out = boc[i] / fac[i];
            let vbi = vb.pp("up_blocks").pp(i);
            up.push(UpBlock {
                upsampler: Upsampler::new(
                    current,
                    out,
                    res[i],
                    causal,
                    &vbi.pp("upsamplers").pp(0),
                )?,
                stack: ResnetStack::new(out, lpb[i + 1], causal, true, &vbi)?,
            });
            current = out;
        }
        Ok(Self {
            patch: cfg.patch_size,
            conv_in: CausalConv3d::new(cfg.latent_channels, boc[0], 3, causal, &vb.pp("conv_in"))?,
            mid: ResnetStack::new(boc[0], lpb[0], causal, true, &vb.pp("mid_block"))?,
            up,
            conv_out: CausalConv3d::new(
                current,
                cfg.out_channels * cfg.patch_size * cfg.patch_size,
                3,
                causal,
                &vb.pp("conv_out"),
            )?,
            time_embedder: TimeEmbedder::new(2 * current, &vb.pp("time_embedder"))?,
            scale_shift_table: vb.get((2, current), "scale_shift_table")?,
            timestep_scale_multiplier: vb.get((), "timestep_scale_multiplier")?,
        })
    }

    /// `z`: `[B, C, F, H, W]`, `temb`: `[B]` → `[B, 3, 8(F−1)+1, 32H, 32W]` in about [−1, 1].
    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    fn forward(&self, z: &Tensor, temb: &Tensor) -> Result<Tensor> {
        let dtype = self.conv_in.dtype();
        let z = z.to_dtype(dtype)?;
        let t = temb
            .to_dtype(dtype)?
            .flatten_all()?
            .broadcast_mul(&self.timestep_scale_multiplier)?;
        let mut h = self.conv_in.forward(&z)?;
        h = self.mid.forward(&h, Some(&t))?;
        for ub in &self.up {
            h = ub.stack.forward(&ub.upsampler.forward(&h)?, Some(&t))?;
        }
        let h = rms_channels(&h)?;
        let b = h.dim(0)?;
        let c = self.scale_shift_table.dim(1)?;
        let ada = self
            .time_embedder
            .forward(&t, dtype)?
            .reshape((b, 2, c))?
            .broadcast_add(&self.scale_shift_table.unsqueeze(0)?)?
            .reshape((b, 2, c, 1, 1, 1))?;
        let (shift, scale) = (ada.i((.., 0))?, ada.i((.., 1))?);
        let h = h
            .broadcast_mul(&(scale + 1.0)?)?
            .broadcast_add(&shift)?
            .silu()?;
        let h = self.conv_out.forward(&h)?;
        // unpatchify: [B, 3·p·p, F, H, W] → [B, 3, F, H·p, W·p] (channel order c, p_w, p_h).
        let p = self.patch;
        let (b, c, f, hh, ww) = h.dims5()?;
        let oc = c / (p * p);
        h.reshape(&[b, oc, 1, p, p, f, hh, ww][..])?
            .permute(vec![0, 1, 5, 2, 6, 4, 7, 3])?
            .contiguous()?
            .reshape((b, oc, f, hh * p, ww * p))
    }
}

/// One temporal chunk of a tiled decode, in latent and output frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporalChunk {
    /// First latent frame decoded.
    pub start: usize,
    /// One past the last latent frame decoded.
    pub end: usize,
    /// First output frame this chunk writes (after dropping its leading frame when
    /// `start > 0`: a chunk's first latent decodes to one frame, the last of that latent's
    /// eight, which the previous chunk already wrote).
    pub out_start: usize,
    /// One past the last output frame it writes: `8·(end − 1) + 1`.
    pub out_end: usize,
}

/// A decode plan over space and time. `spatial` is in latent pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodePlan {
    /// Latent frames.
    pub frames: usize,
    /// Output frames, `8·(frames − 1) + 1`.
    pub out_frames: usize,
    /// Temporal chunks in order; consecutive chunks share at least one latent frame.
    pub chunks: Vec<TemporalChunk>,
    /// Spatial tiles over the latent grid.
    pub spatial: TileLayout,
}

impl DecodePlan {
    /// Whether the plan is one piece (decode without blending).
    #[must_use]
    pub const fn is_single(&self) -> bool {
        self.chunks.len() == 1 && self.spatial.tiles.len() == 1
    }

    /// Pieces in decode order (chunk-major).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.chunks.len() * self.spatial.tiles.len()
    }

    /// Never true: a plan has at least one piece.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Per-output-frame weight of `chunk` over `[out_start, out_end)`, normalised so the
    /// weights of all chunks sum to 1 at every output frame. Linear ramps across overlaps.
    #[must_use]
    pub fn temporal_weights(&self, chunk: usize) -> Vec<f32> {
        let raw = |c: &TemporalChunk, i: usize| -> f32 {
            let mut weight = 1.0_f32;
            let n = c.out_end - c.out_start;
            let k = chunk_index(&self.chunks, c);
            if let Some(prev) = k.checked_sub(1).map(|j| self.chunks[j]) {
                let r = prev.out_end.saturating_sub(c.out_start);
                if r > 0 && i < r {
                    #[allow(clippy::cast_precision_loss)] // frame counts are small
                    let v = (i as f32 + 0.5) / r as f32;
                    weight = weight.min(v);
                }
            }
            if let Some(next) = self.chunks.get(k + 1) {
                let r = c.out_end.saturating_sub(next.out_start);
                if r > 0 && i + r >= n {
                    #[allow(clippy::cast_precision_loss)] // frame counts are small
                    let v = ((n - i) as f32 - 0.5) / r as f32;
                    weight = weight.min(v);
                }
            }
            weight
        };
        let mut sum = vec![0.0_f32; self.out_frames];
        for c in &self.chunks {
            for i in 0..c.out_end - c.out_start {
                sum[c.out_start + i] += raw(c, i);
            }
        }
        let c = self.chunks[chunk];
        (0..c.out_end - c.out_start)
            .map(|i| raw(&c, i) / sum[c.out_start + i])
            .collect()
    }

    /// Per-output-row and per-output-column weights of spatial tile `tile` (scaled by
    /// `scale` output pixels per latent pixel), normalised to sum to 1 over all tiles.
    #[must_use]
    pub fn spatial_weights(&self, tile: usize, scale: usize) -> (Vec<f32>, Vec<f32>) {
        let l = &self.spatial;
        let (mut rs, mut cs) = (
            vec![0.0_f32; l.height * scale],
            vec![0.0_f32; l.width * scale],
        );
        for t in &l.tiles {
            let (r, c) = l.weights_scaled(t, scale);
            // A grid: count each row band once (x == 0) and each column band once (y == 0).
            if t.x == 0 {
                for (i, v) in r.iter().enumerate() {
                    rs[t.y * scale + i] += v;
                }
            }
            if t.y == 0 {
                for (j, v) in c.iter().enumerate() {
                    cs[t.x * scale + j] += v;
                }
            }
        }
        let t = l.tiles[tile];
        let (r, c) = l.weights_scaled(&t, scale);
        (
            r.iter()
                .enumerate()
                .map(|(i, v)| v / rs[t.y * scale + i])
                .collect(),
            c.iter()
                .enumerate()
                .map(|(j, v)| v / cs[t.x * scale + j])
                .collect(),
        )
    }
}

fn chunk_index(chunks: &[TemporalChunk], c: &TemporalChunk) -> usize {
    chunks.iter().position(|x| x == c).unwrap_or(0)
}

/// Tile sizes for decoding, in latent units. A grid that fits in one tile is decoded whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeTiling {
    /// Spatial tile side (latent pixels; × 32 for output pixels).
    pub tile: usize,
    /// Spatial overlap between neighbouring tiles.
    pub overlap: usize,
    /// Latent frames per temporal chunk beyond its first (a chunk spans `chunk + 1`).
    pub chunk: usize,
    /// Latent frames between chunk starts (less than `chunk`, so chunks overlap).
    pub stride: usize,
}

impl Default for DecodeTiling {
    /// One piece up to 768 × 768 × 97 (latent 24 × 24 × 13); beyond that, 768-pixel tiles
    /// with 128 pixels of overlap and 97-frame chunks every 64 frames.
    fn default() -> Self {
        Self {
            tile: 24,
            overlap: 4,
            chunk: 12,
            stride: 8,
        }
    }
}

impl DecodeTiling {
    /// The plan for a `frames × height × width` latent grid.
    #[must_use]
    pub fn plan(&self, frames: usize, height: usize, width: usize) -> DecodePlan {
        let frames = frames.max(1);
        let chunk = self.chunk.max(1);
        let stride = self.stride.clamp(1, chunk);
        let mut chunks = Vec::new();
        let mut start = 0;
        loop {
            let end = (start + chunk + 1).min(frames);
            chunks.push(TemporalChunk {
                start,
                end,
                out_start: if start == 0 { 0 } else { 8 * start + 1 },
                out_end: 8 * (end - 1) + 1,
            });
            if end == frames {
                break;
            }
            start += stride;
        }
        DecodePlan {
            frames,
            out_frames: 8 * (frames - 1) + 1,
            chunks,
            spatial: TileLayout::new(height, width, self.tile.max(1), self.overlap),
        }
    }
}

/// The LTX-Video VAE.
#[derive(Debug, Clone)]
pub struct Vae {
    encoder: Encoder,
    decoder: Decoder,
    latents_mean: Tensor,
    latents_std: Tensor,
    scaling_factor: f64,
    spatial: usize,
}

impl Vae {
    /// Builds the VAE from `vb`, whose paths are the diffusers names without a prefix
    /// (`encoder.conv_in.conv.weight`, `decoder.up_blocks.0.resnets.0.conv1.conv.weight`,
    /// `latents_mean`, `latents_std`, …).
    ///
    /// # Errors
    /// A missing or misshapen tensor, or an inconsistent config.
    pub fn new(cfg: &VaeConfig, vb: &VarBuilder) -> Result<Self> {
        if cfg.spatial_compression_ratio != 32 || cfg.temporal_compression_ratio != 8 {
            candle_core::bail!("only the 32 × 8 VAE layout is supported");
        }
        Ok(Self {
            encoder: Encoder::new(cfg, &vb.pp("encoder"))?,
            decoder: Decoder::new(cfg, &vb.pp("decoder"))?,
            latents_mean: vb.get(cfg.latent_channels, "latents_mean")?,
            latents_std: vb.get(cfg.latent_channels, "latents_std")?,
            scaling_factor: cfg.scaling_factor,
            spatial: cfg.spatial_compression_ratio,
        })
    }

    /// The weights' dtype.
    #[must_use]
    pub fn dtype(&self) -> DType {
        self.decoder.conv_in.dtype()
    }

    /// Encodes pictures `[B, 3, F, H, W]` in [−1, 1] (`F = 8k + 1`, sides multiples of 32)
    /// to the latent distribution's mean `[B, C, k + 1, H/32, W/32]`, **not** normalised
    /// (apply [`Vae::normalize`] before handing it to the transformer).
    ///
    /// # Errors
    /// Bad shapes or a device error.
    pub fn encode(&self, pixels: &Tensor) -> Result<Tensor> {
        let moments = self.encoder.forward(&pixels.to_dtype(self.dtype())?)?;
        let c = moments.dim(1)? / 2;
        moments.i((.., ..c, .., .., ..))
    }

    /// Latents for the transformer: `(z − mean) · scaling / std`, per channel.
    ///
    /// # Errors
    /// Bad shapes or a device error.
    pub fn normalize(&self, z: &Tensor) -> Result<Tensor> {
        let (mean, std) = self.stats(z)?;
        (z.broadcast_sub(&mean)? * self.scaling_factor)?.broadcast_div(&std)
    }

    /// Inverse of [`Vae::normalize`]: `z · std / scaling + mean`, applied before decoding.
    ///
    /// # Errors
    /// Bad shapes or a device error.
    pub fn denormalize(&self, z: &Tensor) -> Result<Tensor> {
        let (mean, std) = self.stats(z)?;
        (z.broadcast_mul(&std)? / self.scaling_factor)?.broadcast_add(&mean)
    }

    fn stats(&self, z: &Tensor) -> Result<(Tensor, Tensor)> {
        let c = z.dim(1)?;
        let shape = (1, c, 1, 1, 1);
        Ok((
            self.latents_mean.reshape(shape)?.to_dtype(z.dtype())?,
            self.latents_std.reshape(shape)?.to_dtype(z.dtype())?,
        ))
    }

    /// Decodes denormalised latents `[B, C, F, H, W]` at decode timestep `temb` (`[B]`) in
    /// one piece: `[B, 3, 8(F−1)+1, 32H, 32W]` in about [−1, 1], in the weights' dtype.
    ///
    /// # Errors
    /// Bad shapes or a device error.
    pub fn decode(&self, z: &Tensor, temb: &Tensor) -> Result<Tensor> {
        self.decoder.forward(z, temb)
    }

    /// Decodes following `plan` (from [`DecodeTiling::plan`] on `z`'s grid), blending the
    /// pieces with normalised weights into an f32 result. `on_piece(i, n)` runs before each
    /// piece; returning `Break` stops and yields `Ok(None)` (used for cancellation).
    ///
    /// # Errors
    /// Bad shapes or a device error.
    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    pub fn decode_tiled(
        &self,
        z: &Tensor,
        temb: &Tensor,
        plan: &DecodePlan,
        on_piece: &mut dyn FnMut(usize, usize) -> ControlFlow<()>,
    ) -> Result<Option<Tensor>> {
        let (b, _, f, h, w) = z.dims5()?;
        if f != plan.frames || h != plan.spatial.height || w != plan.spatial.width {
            candle_core::bail!("decode plan does not match the latent grid");
        }
        let total = plan.len();
        if plan.is_single() {
            if on_piece(0, 1).is_break() {
                return Ok(None);
            }
            return Ok(Some(self.decode(z, temb)?.to_dtype(DType::F32)?));
        }
        let s = self.spatial;
        let device = z.device();
        let mut out = Tensor::zeros((b, 3, plan.out_frames, h * s, w * s), DType::F32, device)?;
        let mut piece = 0;
        for (ci, c) in plan.chunks.iter().enumerate() {
            let wt = plan.temporal_weights(ci);
            let nt = wt.len();
            let wt = Tensor::from_vec(wt, (1, 1, nt, 1, 1), device)?;
            for (ti, t) in plan.spatial.tiles.iter().enumerate() {
                if on_piece(piece, total).is_break() {
                    return Ok(None);
                }
                piece += 1;
                let zt = z
                    .i((.., .., c.start..c.end, t.y..t.y + t.h, t.x..t.x + t.w))?
                    .contiguous()?;
                let dec = self.decode(&zt, temb)?.to_dtype(DType::F32)?;
                let skip = usize::from(c.start > 0);
                let dec = dec.narrow(2, skip, nt)?;
                let (wr, wc) = plan.spatial_weights(ti, s);
                let (nr, nc) = (wr.len(), wc.len());
                let wr = Tensor::from_vec(wr, (1, 1, 1, nr, 1), device)?;
                let wc = Tensor::from_vec(wc, (1, 1, 1, 1, nc), device)?;
                let dec = dec
                    .broadcast_mul(&wt)?
                    .broadcast_mul(&wr)?
                    .broadcast_mul(&wc)?;
                let ranges = (
                    0..b,
                    0..3,
                    c.out_start..c.out_end,
                    t.y * s..t.y * s + nr,
                    t.x * s..t.x * s + nc,
                );
                let cur = out.i(ranges.clone())?;
                out = out.slice_assign(
                    &[ranges.0, ranges.1, ranges.2, ranges.3, ranges.4],
                    &(cur + dec)?,
                )?;
            }
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candle_core::Device;

    #[test]
    fn shuffle_inverts_unshuffle() -> Result<()> {
        let x =
            Tensor::arange(0_f32, 2.0 * 4.0 * 4.0 * 4.0, &Device::Cpu)?.reshape((1, 2, 4, 4, 4))?;
        let y = shuffle(&unshuffle(&x, (2, 2, 2))?, (2, 2, 2))?;
        let d = (x - y)?.abs()?.sum_all()?.to_scalar::<f32>()?;
        assert!(d < 1e-6);
        Ok(())
    }

    #[test]
    fn small_grids_are_one_piece() {
        let p = DecodeTiling::default().plan(13, 16, 24);
        assert!(p.is_single());
        assert_eq!(p.out_frames, 97);
    }
}
