// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/ltx_transformer.rs, itself a port of diffusers' transformer_ltx.py).

//! The LTX-Video transformer (`LTXVideoTransformer3DModel`), patch size 1.
//!
//! Changes from candle-video: the timestep may be `[B]` (one per clip) or `[B, N]` (one per
//! latent token, for image conditioning), feeding the time embedding, every block's
//! scale/shift/gate and the final modulation per token, as diffusers does; attention runs in
//! query chunks to bound memory (fused flash attention on CUDA with `local-flash-attn`); skip-layer guidance and the coordinate-free
//! `RoPE` path are dropped (the distilled preset does not use them).

use std::collections::HashSet;

use candle_core::{D, DType, Device, IndexOp, Module, Result, Tensor};
use candle_nn::VarBuilder;
use mbr_imagegen::local::parts::f8e4m3_value;

use super::config::TransformerConfig;

/// Queries per attention chunk: bounds the score matrix at heads × chunk × keys floats.
const ATTN_CHUNK: usize = 1024;

/// `RoPE` base sizes (frames, height, width) and theta from the reference model.
const ROPE_BASE: (f64, f64, f64) = (20.0, 2048.0, 2048.0);
const ROPE_THETA: f64 = 10_000.0;

/// Parameter-free layer norm over the last dimension.
fn layer_norm_no_params(xs: &Tensor, eps: f64) -> Result<Tensor> {
    let mean = xs.mean_keepdim(D::Minus1)?;
    let xc = xs.broadcast_sub(&mean)?;
    let var = xc.sqr()?.mean_keepdim(D::Minus1)?;
    xc.broadcast_div(&(var + eps)?.sqrt()?)
}

/// RMS norm over the last dimension in f32, with an optional weight.
#[derive(Debug, Clone)]
struct RmsNorm {
    weight: Option<Tensor>,
    eps: f64,
}

impl RmsNorm {
    fn new(dim: usize, eps: f64, affine: bool, vb: &VarBuilder) -> Result<Self> {
        let weight = if affine {
            Some(vb.get(dim, "weight")?)
        } else {
            None
        };
        Ok(Self { weight, eps })
    }

    fn forward(&self, xs: &Tensor) -> Result<Tensor> {
        let dtype = xs.dtype();
        let x = xs.to_dtype(DType::F32)?;
        let ms = x.sqr()?.mean_keepdim(D::Minus1)?;
        let ys = x
            .broadcast_div(&(ms + self.eps)?.sqrt()?)?
            .to_dtype(dtype)?;
        match &self.weight {
            Some(w) => ys.broadcast_mul(&w.to_dtype(dtype)?),
            None => Ok(ys),
        }
    }
}

/// The transformer weights stored as fp8 bytes (`u8` tensors), by path, and the table that
/// turns a byte into its value.
///
/// Each such weight is converted when its layer runs, so only one layer's weight is ever held
/// at full width; the table is exact, and needs no fp8 support from the device.
#[derive(Debug, Clone, Default)]
pub struct Fp8Weights {
    paths: HashSet<String>,
    table: Option<Tensor>,
}

impl Fp8Weights {
    /// Weights at `paths` (e.g. `transformer_blocks.0.attn1.to_q.weight`) are fp8 bytes.
    ///
    /// # Errors
    /// When the table cannot be placed on `device`.
    pub fn new(paths: HashSet<String>, device: &Device) -> Result<Self> {
        let table = if paths.is_empty() {
            None
        } else {
            let values: Vec<f32> = (0..=255u8).map(f8e4m3_value).collect();
            Some(Tensor::from_vec(values, 256, device)?.to_dtype(DType::BF16)?)
        };
        Ok(Self { paths, table })
    }

    /// Whether any weight is fp8.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

/// A linear layer whose weight is either ready to use or fp8 bytes plus their table.
#[derive(Debug, Clone)]
struct Linear {
    weight: Tensor,
    bias: Option<Tensor>,
    table: Option<Tensor>,
}

impl Linear {
    const fn weight(&self) -> &Tensor {
        &self.weight
    }
}

impl Module for Linear {
    fn forward(&self, xs: &Tensor) -> Result<Tensor> {
        let weight = match &self.table {
            Some(table) => table
                .index_select(&self.weight.flatten_all()?, 0)?
                .reshape(self.weight.shape())?
                .to_dtype(xs.dtype())?,
            None => self.weight.clone(),
        };
        candle_nn::Linear::new(weight, self.bias.clone()).forward(xs)
    }
}

/// A linear layer that may be stored as fp8 (see [`Fp8Weights`]).
fn linear_b(
    inp: usize,
    out: usize,
    bias: bool,
    vb: &VarBuilder,
    fp8: &Fp8Weights,
) -> Result<Linear> {
    let path = format!("{}.weight", vb.prefix());
    let (weight, table) = match &fp8.table {
        Some(table) if fp8.paths.contains(&path) => (
            vb.get_with_hints_dtype((out, inp), "weight", candle_nn::Init::Const(0.), DType::U8)?,
            Some(table.clone()),
        ),
        _ => (vb.get((out, inp), "weight")?, None),
    };
    let bias = if bias {
        Some(vb.get(out, "bias")?)
    } else {
        None
    };
    Ok(Linear {
        weight,
        bias,
        table,
    })
}

/// A linear layer with a bias, never fp8.
fn linear(inp: usize, out: usize, vb: &VarBuilder) -> Result<Linear> {
    linear_b(inp, out, true, vb, &Fp8Weights::default())
}

/// tanh-approximated `GELU` in f32.
fn gelu_approximate(x: &Tensor) -> Result<Tensor> {
    let dtype = x.dtype();
    x.to_dtype(DType::F32)?.gelu()?.to_dtype(dtype)
}

/// `net.0` (linear + `GELU`) and `net.2` (linear), 4× wide.
#[derive(Debug, Clone)]
struct FeedForward {
    proj: Linear,
    out: Linear,
}

impl FeedForward {
    fn new(dim: usize, vb: &VarBuilder, fp8: &Fp8Weights) -> Result<Self> {
        let hidden = dim * 4;
        Ok(Self {
            proj: linear_b(dim, hidden, true, &vb.pp("net.0").pp("proj"), fp8)?,
            out: linear_b(hidden, dim, true, &vb.pp("net.2"), fp8)?,
        })
    }

    fn forward(&self, xs: &Tensor) -> Result<Tensor> {
        self.out
            .forward(&gelu_approximate(&self.proj.forward(xs)?)?)
    }
}

/// Two linears with an activation between (caption projection: `GELU`; time MLP: `SiLU`).
#[derive(Debug, Clone)]
struct Mlp2 {
    linear_1: Linear,
    linear_2: Linear,
    silu: bool,
}

impl Mlp2 {
    fn new(inp: usize, hidden: usize, silu: bool, vb: &VarBuilder) -> Result<Self> {
        Ok(Self {
            linear_1: linear(inp, hidden, &vb.pp("linear_1"))?,
            linear_2: linear(hidden, hidden, &vb.pp("linear_2"))?,
            silu,
        })
    }

    fn forward(&self, xs: &Tensor) -> Result<Tensor> {
        let x = self.linear_1.forward(xs)?;
        let x = if self.silu {
            x.silu()?
        } else {
            gelu_approximate(&x)?
        };
        self.linear_2.forward(&x)
    }
}

/// Sinusoidal timestep features, `[cos, sin]` order (`flip_sin_to_cos`), shift 0.
pub(crate) fn timestep_features(t: &Tensor, dim: usize) -> Result<Tensor> {
    let half = dim / 2;
    #[allow(clippy::cast_precision_loss)] // half is 128
    let inv: Vec<f32> = (0..half)
        .map(|i| 1.0 / 10_000_f32.powf(i as f32 / half as f32))
        .collect();
    let inv = Tensor::new(inv.as_slice(), t.device())?.unsqueeze(0)?;
    let f = t.to_dtype(DType::F32)?.unsqueeze(1)?.broadcast_mul(&inv)?;
    Tensor::cat(&[f.cos()?, f.sin()?], D::Minus1)
}

/// `adaln_single`: timestep → (6 × dim modulation, dim embedding).
#[derive(Debug, Clone)]
struct AdaLayerNormSingle {
    emb: Mlp2,
    linear: Linear,
}

impl AdaLayerNormSingle {
    fn new(dim: usize, vb: &VarBuilder) -> Result<Self> {
        Ok(Self {
            emb: Mlp2::new(256, dim, true, &vb.pp("emb").pp("timestep_embedder"))?,
            linear: linear(dim, 6 * dim, &vb.pp("linear"))?,
        })
    }

    /// `t`: `[M]` → (`[M, 6·dim]`, `[M, dim]`).
    fn forward(&self, t: &Tensor, dtype: DType) -> Result<(Tensor, Tensor)> {
        let emb = self
            .emb
            .forward(&timestep_features(t, 256)?.to_dtype(dtype)?)?;
        Ok((self.linear.forward(&emb.silu()?)?, emb))
    }
}

/// Rotates interleaved pairs: x·cos + rot(x)·sin, with rot(a, b) = (−b, a).
fn apply_rotary_emb(x: &Tensor, cos: &Tensor, sin: &Tensor) -> Result<Tensor> {
    let dtype = x.dtype();
    let x = x.to_dtype(DType::F32)?;
    let (b, s, c) = x.dims3()?;
    let pairs = x.reshape((b, s, c / 2, 2))?;
    let re = pairs.i((.., .., .., 0))?;
    let im = pairs.i((.., .., .., 1))?;
    let rot = Tensor::stack(&[im.neg()?, re], D::Minus1)?.reshape((b, s, c))?;
    x.broadcast_mul(cos)?
        .broadcast_add(&rot.broadcast_mul(sin)?)?
        .to_dtype(dtype)
}

/// `RoPE` (cos, sin), each `[B, S, dim]`, from `[B, S, 3]` coordinates (frame time in
/// seconds, pixel row, pixel column), as the reference pipeline prepares them.
fn rope(coords: &Tensor, dim: usize) -> Result<(Tensor, Tensor)> {
    let device = coords.device();
    let (base_f, base_h, base_w) = ROPE_BASE;
    let grid = Tensor::stack(
        &[
            coords.i((.., .., 0))?.affine(1.0 / base_f, 0.0)?,
            coords.i((.., .., 1))?.affine(1.0 / base_h, 0.0)?,
            coords.i((.., .., 2))?.affine(1.0 / base_w, 0.0)?,
        ],
        D::Minus1,
    )?
    .to_dtype(DType::F32)?;
    let steps = dim / 6;
    // theta ** linspace(0, 1, steps) * pi / 2
    #[allow(clippy::cast_precision_loss)] // steps is dim / 6, far below 2^23
    let freqs: Vec<f32> = (0..steps)
        .map(|i| {
            let e = if steps > 1 {
                i as f64 / (steps - 1) as f64
            } else {
                0.0
            };
            #[allow(clippy::cast_possible_truncation)] // a frequency, f32 is the compute type
            let v = (ROPE_THETA.powf(e) * std::f64::consts::FRAC_PI_2) as f32;
            v
        })
        .collect();
    let freqs = Tensor::new(freqs.as_slice(), device)?.reshape((1, 1, 1, steps))?;
    let freqs = grid
        .unsqueeze(D::Minus1)?
        .affine(2.0, -1.0)?
        .broadcast_mul(&freqs)?; // [B, S, 3, steps]
    let freqs = freqs
        .transpose(D::Minus1, D::Minus2)?
        .contiguous()?
        .flatten_from(2)?;
    let interleave2 = |t: &Tensor| -> Result<Tensor> {
        let (b, s, c) = t.dims3()?;
        Tensor::stack(&[t, t], D::Minus1)?.reshape((b, s, 2 * c))
    };
    let mut cos = interleave2(&freqs.cos()?)?;
    let mut sin = interleave2(&freqs.sin()?)?;
    let rem = dim % 6;
    if rem != 0 {
        let (b, s, _) = cos.dims3()?;
        cos = Tensor::cat(
            &[Tensor::ones((b, s, rem), DType::F32, device)?, cos],
            D::Minus1,
        )?;
        sin = Tensor::cat(
            &[Tensor::zeros((b, s, rem), DType::F32, device)?, sin],
            D::Minus1,
        )?;
    }
    Ok((cos, sin))
}

/// Attention with RMS-normed Q and K across heads (`rms_norm_across_heads`).
#[derive(Debug, Clone)]
struct Attention {
    heads: usize,
    head_dim: usize,
    norm_q: RmsNorm,
    norm_k: RmsNorm,
    to_q: Linear,
    to_k: Linear,
    to_v: Linear,
    to_out: Linear,
}

impl Attention {
    fn new(
        query_dim: usize,
        kv_dim: usize,
        heads: usize,
        head_dim: usize,
        vb: &VarBuilder,
        fp8: &Fp8Weights,
    ) -> Result<Self> {
        let inner = heads * head_dim;
        Ok(Self {
            heads,
            head_dim,
            norm_q: RmsNorm::new(inner, 1e-5, true, &vb.pp("norm_q"))?,
            norm_k: RmsNorm::new(inner, 1e-5, true, &vb.pp("norm_k"))?,
            to_q: linear_b(query_dim, inner, true, &vb.pp("to_q"), fp8)?,
            to_k: linear_b(kv_dim, inner, true, &vb.pp("to_k"), fp8)?,
            to_v: linear_b(kv_dim, inner, true, &vb.pp("to_v"), fp8)?,
            to_out: linear_b(inner, query_dim, true, &vb.pp("to_out").pp("0"), fp8)?,
        })
    }

    /// `xs`: `[B, S, dim]`; `context`: `[B, K, dim]` (self-attention when `None`); `bias`:
    /// additive `[B, 1, K]`; `rope`: (cos, sin) `[B, S, dim]`.
    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    fn forward(
        &self,
        xs: &Tensor,
        context: Option<&Tensor>,
        bias: Option<&Tensor>,
        rope: Option<(&Tensor, &Tensor)>,
    ) -> Result<Tensor> {
        let (b, q_len, _) = xs.dims3()?;
        let ctx = context.unwrap_or(xs);
        let k_len = ctx.dim(1)?;
        let mut q = self.norm_q.forward(&self.to_q.forward(xs)?)?;
        let mut k = self.norm_k.forward(&self.to_k.forward(ctx)?)?;
        let v = self.to_v.forward(ctx)?;
        if let Some((cos, sin)) = rope {
            q = apply_rotary_emb(&q, cos, sin)?;
            k = apply_rotary_emb(&k, cos, sin)?;
        }
        let dtype = q.dtype();
        #[allow(clippy::cast_precision_loss)] // head width is 64
        let scale = 1.0 / (self.head_dim as f64).sqrt();
        // Fused attention on CUDA for the unmasked (self-attention) case, as the spike ran it:
        // 2.5× faster per step than the chunked path below at 768 × 512 × 97.
        #[cfg(feature = "local-flash-attn")]
        if bias.is_none() && xs.device().is_cuda() {
            let bhsd = |t: &Tensor, n: usize| -> Result<Tensor> {
                t.reshape((b, n, self.heads, self.head_dim))?
                    .to_dtype(DType::BF16)?
                    .contiguous()
            };
            #[allow(clippy::cast_possible_truncation)] // 1/8: exact in f32
            let out = candle_flash_attn::flash_attn(
                &bhsd(&q, q_len)?,
                &bhsd(&k, k_len)?,
                &bhsd(&v, k_len)?,
                scale as f32,
                false,
            )?;
            let out = out
                .reshape((b, q_len, self.heads * self.head_dim))?
                .to_dtype(dtype)?;
            return self.to_out.forward(&out);
        }
        let heads = |t: Tensor, n: usize| -> Result<Tensor> {
            t.reshape((b, n, self.heads, self.head_dim))?
                .transpose(1, 2)?
                .contiguous()?
                .to_dtype(DType::F32)
        };
        let q = heads(q, q_len)?;
        let kt = heads(k, k_len)?.t()?.contiguous()?;
        let v = heads(v, k_len)?;
        let bias = bias
            .map(|m| m.to_dtype(DType::F32)?.unsqueeze(1))
            .transpose()?; // [B, 1, 1, K]
        let mut outs = Vec::with_capacity(q_len.div_ceil(ATTN_CHUNK));
        let mut start = 0;
        while start < q_len {
            let n = ATTN_CHUNK.min(q_len - start);
            let mut att = (q.narrow(2, start, n)?.matmul(&kt)? * scale)?;
            if let Some(m) = &bias {
                att = att.broadcast_add(m)?;
            }
            let att = candle_nn::ops::softmax_last_dim(&att)?;
            outs.push(att.matmul(&v)?);
            start += n;
        }
        let out = Tensor::cat(&outs, 2)?
            .to_dtype(dtype)?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((b, q_len, self.heads * self.head_dim))?;
        self.to_out.forward(&out)
    }
}

/// Splits `ada = table + temb` (`[B, T, n, dim]`) into its `n` rows, each `[B, T, dim]`
/// (`T` is 1 for a per-clip timestep or `S` for per-token ones; both broadcast over `S`).
fn modulation(table: &Tensor, temb: &Tensor, n: usize) -> Result<Vec<Tensor>> {
    let (b, t, width) = temb.dims3()?;
    let dim = width / n;
    let ada = temb
        .reshape((b, t, n, dim))?
        .broadcast_add(&table.to_dtype(temb.dtype())?.unsqueeze(0)?.unsqueeze(0)?)?;
    (0..n).map(|i| ada.i((.., .., i, ..))).collect()
}

/// `x · (1 + scale) + shift`, broadcasting `[B, T, dim]` over `[B, S, dim]`.
fn modulate(x: &Tensor, scale: &Tensor, shift: &Tensor) -> Result<Tensor> {
    x.broadcast_mul(&(scale + 1.0)?)?.broadcast_add(shift)
}

/// One transformer block: self-attention with `RoPE`, cross-attention, feed-forward.
#[derive(Debug, Clone)]
struct Block {
    norm1: RmsNorm,
    attn1: Attention,
    norm2: RmsNorm,
    attn2: Attention,
    ff: FeedForward,
    scale_shift_table: Tensor,
}

impl Block {
    fn new(cfg: &TransformerConfig, vb: &VarBuilder, fp8: &Fp8Weights) -> Result<Self> {
        let dim = cfg.inner_dim();
        let (h, hd) = (cfg.num_attention_heads, cfg.attention_head_dim);
        Ok(Self {
            norm1: RmsNorm::new(dim, cfg.norm_eps, false, &vb.pp("norm1"))?,
            attn1: Attention::new(dim, dim, h, hd, &vb.pp("attn1"), fp8)?,
            norm2: RmsNorm::new(dim, cfg.norm_eps, false, &vb.pp("norm2"))?,
            attn2: Attention::new(dim, cfg.cross_attention_dim, h, hd, &vb.pp("attn2"), fp8)?,
            ff: FeedForward::new(dim, &vb.pp("ff"), fp8)?,
            scale_shift_table: vb.get((6, dim), "scale_shift_table")?,
        })
    }

    fn forward(
        &self,
        xs: &Tensor,
        context: &Tensor,
        temb: &Tensor,
        rope: (&Tensor, &Tensor),
        bias: Option<&Tensor>,
    ) -> Result<Tensor> {
        let m = modulation(&self.scale_shift_table, temb, 6)?;
        let (shift_msa, scale_msa, gate_msa) = (&m[0], &m[1], &m[2]);
        let (shift_mlp, scale_mlp, gate_mlp) = (&m[3], &m[4], &m[5]);
        let h = modulate(&self.norm1.forward(xs)?, scale_msa, shift_msa)?;
        let a = self.attn1.forward(&h, None, None, Some(rope))?;
        let xs = xs.broadcast_add(&a.broadcast_mul(gate_msa)?)?;
        let a = self.attn2.forward(&xs, Some(context), bias, None)?;
        let xs = (xs + a)?;
        let h = modulate(&self.norm2.forward(&xs)?, scale_mlp, shift_mlp)?;
        let f = self.ff.forward(&h)?;
        xs.broadcast_add(&f.broadcast_mul(gate_mlp)?)
    }
}

/// The LTX-Video transformer: predicts the flow velocity of packed latent tokens.
#[derive(Debug, Clone)]
pub struct Transformer {
    proj_in: Linear,
    scale_shift_table: Tensor,
    time_embed: AdaLayerNormSingle,
    caption_projection: Mlp2,
    blocks: Vec<Block>,
    proj_out: Linear,
    inner_dim: usize,
}

impl Transformer {
    /// Builds the model from `vb`, whose paths are the diffusers names without a prefix
    /// (`proj_in.weight`, `transformer_blocks.0.attn1.to_q.weight`, …). Weights listed in
    /// `fp8` are fp8 bytes, converted per layer when it runs.
    ///
    /// # Errors
    /// A missing or misshapen tensor.
    pub fn new(cfg: &TransformerConfig, vb: &VarBuilder, fp8: &Fp8Weights) -> Result<Self> {
        let dim = cfg.inner_dim();
        if cfg.cross_attention_dim != dim {
            candle_core::bail!("cross_attention_dim must equal the model width");
        }
        let blocks = (0..cfg.num_layers)
            .map(|i| Block::new(cfg, &vb.pp("transformer_blocks").pp(i), fp8))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            proj_in: linear(cfg.in_channels, dim, &vb.pp("proj_in"))?,
            scale_shift_table: vb.get((2, dim), "scale_shift_table")?,
            time_embed: AdaLayerNormSingle::new(dim, &vb.pp("time_embed"))?,
            caption_projection: Mlp2::new(
                cfg.caption_channels,
                dim,
                false,
                &vb.pp("caption_projection"),
            )?,
            blocks,
            proj_out: linear(dim, cfg.out_channels, &vb.pp("proj_out"))?,
            inner_dim: dim,
        })
    }

    /// The weights' dtype (inputs are cast to it).
    #[must_use]
    pub fn dtype(&self) -> DType {
        self.proj_in.weight().dtype()
    }

    /// One prediction.
    ///
    /// - `latents`: packed tokens `[B, N, C]` (see [`super::pack_latents`]), any float dtype.
    /// - `text`: T5 output `[B, K, caption_channels]`.
    /// - `text_mask`: `[B, K]`, 1 for real tokens and 0 for padding, or `None`.
    /// - `timestep`: model time in [0, 1000], `[B]` (one per clip) or `[B, N]` (one per
    ///   token; image conditioning passes `t · (1 − mask)`). `[B]` behaves exactly as before.
    /// - `coords`: `[B, N, 3]` from [`video_coords`].
    ///
    /// Returns the velocity `[B, N, out_channels]` in the weights' dtype.
    ///
    /// # Errors
    /// Mismatched shapes, or a device error.
    pub fn forward(
        &self,
        latents: &Tensor,
        text: &Tensor,
        text_mask: Option<&Tensor>,
        timestep: &Tensor,
        coords: &Tensor,
    ) -> Result<Tensor> {
        let dtype = self.dtype();
        let (b, n, _) = latents.dims3()?;
        let per_token = match timestep.dims() {
            [tb] if *tb == b => 1,
            [tb, tn] if *tb == b && *tn == n => n,
            other => candle_core::bail!("timestep must be [{b}] or [{b}, {n}], got {other:?}"),
        };
        let xs = self.proj_in.forward(&latents.to_dtype(dtype)?)?;
        let (temb, emb) = self.time_embed.forward(&timestep.flatten_all()?, dtype)?;
        let temb = temb.reshape((b, per_token, 6 * self.inner_dim))?;
        let emb = emb.reshape((b, per_token, self.inner_dim))?;
        let context = self.caption_projection.forward(&text.to_dtype(dtype)?)?;
        // (1 − mask) · −10000 as an additive bias, [B, 1, K].
        let bias = text_mask
            .map(|m| (m.to_dtype(dtype)?.affine(-1.0, 1.0)? * -10_000.0)?.unsqueeze(1))
            .transpose()?;
        let (cos, sin) = rope(coords, self.inner_dim)?;
        let mut xs = xs;
        for block in &self.blocks {
            xs = block.forward(&xs, &context, &temb, (&cos, &sin), bias.as_ref())?;
        }
        // scale_shift_table[None, None] + embedded_timestep[:, :, None]: [B, T, 2, dim].
        let ss = emb.unsqueeze(2)?.broadcast_add(
            &self
                .scale_shift_table
                .to_dtype(emb.dtype())?
                .unsqueeze(0)?
                .unsqueeze(0)?,
        )?;
        let (shift, scale) = (ss.i((.., .., 0, ..))?, ss.i((.., .., 1, ..))?);
        let xs = modulate(&layer_norm_no_params(&xs, 1e-6)?, &scale, &shift)?;
        self.proj_out.forward(&xs)
    }
}

/// `RoPE` coordinates for an `f × h × w` latent grid, `[batch, f·h·w, 3]`, in token order.
///
/// Columns: the frame's time in seconds with the causal first-frame fix `(8·i + 1 − 8).max(0) / fps`,
/// and pixel row and column (`32 · i`).
///
/// # Errors
/// A device error.
pub fn video_coords(
    batch: usize,
    (f, h, w): (usize, usize, usize),
    frame_rate: f64,
    device: &Device,
) -> Result<Tensor> {
    let mut v = Vec::with_capacity(f * h * w * 3);
    for fi in 0..f {
        for hi in 0..h {
            for wi in 0..w {
                #[allow(clippy::cast_precision_loss)] // grid indices are tiny
                let (ff, hf, wf) = (fi as f64, hi as f64, wi as f64);
                #[allow(clippy::cast_possible_truncation)] // coordinates are f32 in the model
                v.extend_from_slice(&[
                    (ff.mul_add(8.0, -7.0).max(0.0) / frame_rate) as f32,
                    (hf * 32.0) as f32,
                    (wf * 32.0) as f32,
                ]);
            }
        }
    }
    Tensor::from_vec(v, (1, f * h * w, 3), device)?.repeat((batch, 1, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_fp8_linear_matches_one_built_from_the_decoded_values() -> Result<()> {
        let bytes: Vec<u8> = vec![0x38, 0xb8, 0x7e, 0x01, 0x40, 0x30];
        let decoded: Vec<f32> = bytes.iter().map(|b| f8e4m3_value(*b)).collect();
        let dev = Device::Cpu;
        let mut map = std::collections::HashMap::new();
        map.insert(
            "w.weight".to_owned(),
            Tensor::from_vec(bytes, (2, 3), &dev)?,
        );
        map.insert("w.bias".to_owned(), Tensor::new(&[0.5f32, -0.25], &dev)?);
        let vb = VarBuilder::from_tensors(map, DType::F32, &dev);
        let fp8 = Fp8Weights::new(HashSet::from(["w.weight".to_owned()]), &dev)?;
        let layer = linear_b(3, 2, true, &vb.pp("w"), &fp8)?;
        assert_eq!(layer.weight().dtype(), DType::U8);
        let reference = candle_nn::Linear::new(
            Tensor::from_vec(decoded, (2, 3), &dev)?,
            Some(Tensor::new(&[0.5f32, -0.25], &dev)?),
        );
        let xs = Tensor::new(&[[1.0f32, 2.0, -3.0]], &dev)?;
        assert_eq!(
            layer.forward(&xs)?.to_vec2::<f32>()?,
            reference.forward(&xs)?.to_vec2::<f32>()?
        );
        Ok(())
    }

    #[test]
    fn coords_follow_token_order() -> Result<()> {
        let c = video_coords(1, (2, 1, 2), 25.0, &Device::Cpu)?;
        let v = c.flatten_all()?.to_vec1::<f32>()?;
        // token (f=1, h=0, w=1): t = (8 + 1 - 8) / 25, row 0, column 32.
        assert!((v[9] - 1.0 / 25.0).abs() < 1e-6);
        assert!((v[11] - 32.0).abs() < 1e-6);
        assert!(v[0].abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn rope_pads_when_dim_is_not_a_multiple_of_6() -> Result<()> {
        let c = video_coords(1, (1, 1, 1), 25.0, &Device::Cpu)?;
        let (cos, sin) = rope(&c, 32)?;
        assert_eq!(cos.dims3()?, (1, 1, 32));
        let s = sin.flatten_all()?.to_vec1::<f32>()?;
        assert!(s[0].abs() < 1e-6 && s[1].abs() < 1e-6);
        Ok(())
    }
}
