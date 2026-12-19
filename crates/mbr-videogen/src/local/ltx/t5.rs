// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/quantized_t5_encoder.rs).

//! T5 v1.1 encoder from a llama.cpp GGUF (`enc.blk.N.*`, `token_embd.weight`), which
//! candle's own `quantized_t5` does not read.
//!
//! Changes from candle-video: the GGUF is read through `gguf_file::Content` from a plain
//! `File` (no memory map); the relative-position buckets come from the config; debug output
//! is dropped. Weights stay quantised in memory and are dequantised per use, as in
//! candle-video, but in row chunks on every core rather than on one thread (which was most
//! of a 15 s encode), and the embedding dequantises only the rows a description uses. The
//! arithmetic is unchanged: `QMatMul`'s integer path was tried and rejected, because
//! quantising T5-XXL's activations (which have large outliers) moved some token embeddings
//! to a cosine of 0.5 against this path.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use candle_core::quantized::{QTensor, ggml_file, gguf_file};
use candle_core::{D, DType, Device, Result, Tensor};

/// T5 encoder shapes.
#[derive(Debug, Clone, PartialEq)]
pub struct T5Config {
    /// Vocabulary size.
    pub vocab_size: usize,
    /// Model width.
    pub d_model: usize,
    /// Width of one head.
    pub d_kv: usize,
    /// Feed-forward width.
    pub d_ff: usize,
    /// Encoder blocks.
    pub num_layers: usize,
    /// Attention heads.
    pub num_heads: usize,
    /// Relative-position buckets.
    pub relative_attention_num_buckets: usize,
    /// Distance at which buckets saturate.
    pub relative_attention_max_distance: usize,
    /// RMS norm epsilon.
    pub layer_norm_epsilon: f64,
}

impl T5Config {
    /// T5 v1.1 XXL (LTX-Video's text encoder).
    #[must_use]
    pub const fn t5_xxl() -> Self {
        Self {
            vocab_size: 32128,
            d_model: 4096,
            d_kv: 64,
            d_ff: 10240,
            num_layers: 24,
            num_heads: 64,
            relative_attention_num_buckets: 32,
            relative_attention_max_distance: 128,
            layer_norm_epsilon: 1e-6,
        }
    }
}

/// Quantised tensors by name.
struct Weights {
    map: HashMap<String, Arc<QTensor>>,
}

impl Weights {
    fn get(&self, want: [usize; 2], name: &str) -> Result<Arc<QTensor>> {
        let t = self
            .map
            .get(name)
            .ok_or_else(|| candle_core::Error::CannotFindTensor {
                path: name.to_owned(),
            })?;
        if t.shape().dims() != want.as_slice() {
            candle_core::bail!("shape mismatch for {name}, expected {want:?}");
        }
        Ok(t.clone())
    }

    fn vector(&self, len: usize, name: &str, device: &Device) -> Result<Tensor> {
        let t = self
            .map
            .get(name)
            .ok_or_else(|| candle_core::Error::CannotFindTensor {
                path: name.to_owned(),
            })?;
        if t.shape().dims() != [len] {
            candle_core::bail!("shape mismatch for {name}, expected [{len}]");
        }
        t.dequantize(device)
    }
}

/// Splits a quantised `[rows, k]` matrix into row chunks, each its own `QTensor`. Rows are
/// whole blocks, so a chunk is a contiguous byte range of the original.
fn row_chunks(w: &QTensor, parts: usize) -> Result<Vec<QTensor>> {
    let (rows, k) = w.shape().dims2()?;
    let dtype = w.dtype();
    let row_bytes = k / dtype.block_size() * dtype.type_size();
    let data = w.data()?;
    let per = rows.div_ceil(parts.clamp(1, rows));
    (0..rows)
        .step_by(per)
        .map(|start| {
            let n = per.min(rows - start);
            ggml_file::qtensor_from_ggml(
                dtype,
                &data[start * row_bytes..(start + n) * row_bytes],
                vec![n, k],
                &w.device(),
            )
        })
        .collect()
}

/// Dequantises every chunk at once, one thread each.
fn dequantize_parallel(chunks: &[QTensor], device: &Device) -> Result<Vec<Tensor>> {
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .iter()
            .map(|c| s.spawn(move || c.dequantize(device)))
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(candle_core::Error::Msg("dequantise thread".into())))
            })
            .collect()
    })
}

/// `x @ Wᵀ` with `W` dequantised on use, in parallel row chunks; each chunk gives a slice of
/// the output columns.
struct QLinear(Vec<QTensor>);

impl QLinear {
    fn new(w: &QTensor) -> Result<Self> {
        row_chunks(w, candle_core::utils::get_num_threads()).map(Self)
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let outs = dequantize_parallel(&self.0, x.device())?
            .iter()
            .map(|w| x.broadcast_matmul(&w.t()?))
            .collect::<Result<Vec<_>>>()?;
        Tensor::cat(&outs, D::Minus1)
    }
}

/// T5 RMS norm (no mean removal) with a weight.
struct RmsNorm {
    weight: Tensor,
    eps: f64,
}

impl RmsNorm {
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let ms = x.sqr()?.mean_keepdim(D::Minus1)?;
        x.broadcast_div(&(ms + self.eps)?.sqrt()?)?
            .broadcast_mul(&self.weight)
    }
}

struct Block {
    attn_norm: RmsNorm,
    q: QLinear,
    k: QLinear,
    v: QLinear,
    o: QLinear,
    ffn_norm: RmsNorm,
    up: QLinear,
    gate: QLinear,
    down: QLinear,
}

/// The quantised T5 encoder. Runs in f32 on the device it was loaded on.
pub struct T5Encoder {
    /// `[vocab, d_model]`, quantised; rows are dequantised as they are looked up.
    embedding: Arc<QTensor>,
    device: Device,
    rel_bias: Tensor,
    blocks: Vec<Block>,
    final_norm: RmsNorm,
    cfg: T5Config,
}

impl std::fmt::Debug for T5Encoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("T5Encoder")
            .field("layers", &self.blocks.len())
            .finish_non_exhaustive()
    }
}

impl T5Encoder {
    /// Reads a GGUF from `reader` (a `File`, read sequentially, no memory map).
    ///
    /// # Errors
    /// A malformed GGUF, or a missing or misshapen tensor.
    pub fn read<R: Read + Seek>(reader: &mut R, cfg: T5Config, device: &Device) -> Result<Self> {
        let content = gguf_file::Content::read(reader)?;
        let mut map = HashMap::with_capacity(content.tensor_infos.len());
        let names: Vec<String> = content.tensor_infos.keys().cloned().collect();
        for name in names {
            let t = content.tensor(reader, &name, device)?;
            map.insert(name, Arc::new(t));
        }
        Self::from_weights(&Weights { map }, cfg, device)
    }

    fn from_weights(w: &Weights, cfg: T5Config, device: &Device) -> Result<Self> {
        let (dm, inner, ff) = (cfg.d_model, cfg.num_heads * cfg.d_kv, cfg.d_ff);
        let eps = cfg.layer_norm_epsilon;
        let norm = |name: &str| -> Result<RmsNorm> {
            Ok(RmsNorm {
                weight: w.vector(dm, name, device)?,
                eps,
            })
        };
        let blocks = (0..cfg.num_layers)
            .map(|i| {
                let p = format!("enc.blk.{i}");
                Ok(Block {
                    attn_norm: norm(&format!("{p}.attn_norm.weight"))?,
                    q: QLinear::new(w.get([inner, dm], &format!("{p}.attn_q.weight"))?.as_ref())?,
                    k: QLinear::new(w.get([inner, dm], &format!("{p}.attn_k.weight"))?.as_ref())?,
                    v: QLinear::new(w.get([inner, dm], &format!("{p}.attn_v.weight"))?.as_ref())?,
                    o: QLinear::new(w.get([dm, inner], &format!("{p}.attn_o.weight"))?.as_ref())?,
                    ffn_norm: norm(&format!("{p}.ffn_norm.weight"))?,
                    up: QLinear::new(w.get([ff, dm], &format!("{p}.ffn_up.weight"))?.as_ref())?,
                    gate: QLinear::new(w.get([ff, dm], &format!("{p}.ffn_gate.weight"))?.as_ref())?,
                    down: QLinear::new(w.get([dm, ff], &format!("{p}.ffn_down.weight"))?.as_ref())?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            embedding: w.get([cfg.vocab_size, dm], "token_embd.weight")?,
            device: device.clone(),
            rel_bias: w
                .get(
                    [cfg.relative_attention_num_buckets, cfg.num_heads],
                    "enc.blk.0.attn_rel_b.weight",
                )?
                .dequantize(&Device::Cpu)?,
            blocks,
            final_norm: norm("enc.output_norm.weight")?,
            cfg,
        })
    }

    /// Model width (4096 for XXL).
    #[must_use]
    pub const fn d_model(&self) -> usize {
        self.cfg.d_model
    }

    /// Encodes token ids `[B, L]` (u32) with an optional `[B, L]` mask (1 keep, 0 pad) to
    /// `[B, L, d_model]` f32.
    ///
    /// # Errors
    /// Bad shapes or a device error.
    #[allow(clippy::many_single_char_names)] // tensor axes (b, c, t, h, w) named as in the reference code
    pub fn forward(&self, ids: &Tensor, mask: Option<&Tensor>) -> Result<Tensor> {
        let (b, l) = ids.dims2()?;
        let device = &self.device;
        let mut h = self.embed(ids)?.reshape((b, l, self.cfg.d_model))?;
        let pos = self.position_bias(l)?.to_device(device)?;
        let bias = match mask {
            Some(m) => {
                let m = m
                    .to_device(device)?
                    .to_dtype(DType::F32)?
                    .reshape((b, 1, 1, l))?;
                pos.broadcast_add(&(m.affine(-1.0, 1.0)? * -1e9)?)?
            }
            None => pos,
        };
        let (nh, dk) = (self.cfg.num_heads, self.cfg.d_kv);
        let split = |t: Tensor| -> Result<Tensor> {
            t.reshape((b, l, nh, dk))?.transpose(1, 2)?.contiguous()
        };
        for blk in &self.blocks {
            let x = blk.attn_norm.forward(&h)?;
            let q = split(blk.q.forward(&x)?)?;
            let k = split(blk.k.forward(&x)?)?;
            let v = split(blk.v.forward(&x)?)?;
            // T5 does not scale scores by 1/sqrt(d_kv).
            let s = q.matmul(&k.t()?.contiguous()?)?.broadcast_add(&bias)?;
            let a = candle_nn::ops::softmax_last_dim(&s)?.matmul(&v)?;
            let a = a.transpose(1, 2)?.contiguous()?.reshape((b, l, nh * dk))?;
            h = (h + blk.o.forward(&a)?)?;
            let x = blk.ffn_norm.forward(&h)?;
            let g = blk.gate.forward(&x)?.gelu()?; // gelu_new (tanh)
            h = (h + blk.down.forward(&(g * blk.up.forward(&x)?)?)?)?;
        }
        self.final_norm.forward(&h)
    }

    /// Looks up token rows, dequantising only those rows: `[B·L, d_model]`.
    fn embed(&self, ids: &Tensor) -> Result<Tensor> {
        let table = &self.embedding;
        let (vocab, d) = table.shape().dims2()?;
        let dtype = table.dtype();
        let row_bytes = d / dtype.block_size() * dtype.type_size();
        let data = table.data()?;
        let rows = ids
            .flatten_all()?
            .to_vec1::<u32>()?
            .into_iter()
            .map(|id| {
                let id = id as usize;
                if id >= vocab {
                    candle_core::bail!("token id {id} is outside the vocabulary ({vocab})");
                }
                ggml_file::qtensor_from_ggml(
                    dtype,
                    &data[id * row_bytes..(id + 1) * row_bytes],
                    vec![1, d],
                    &Device::Cpu,
                )?
                .dequantize(&self.device)
            })
            .collect::<Result<Vec<_>>>()?;
        Tensor::cat(&rows, 0)
    }

    /// Bidirectional relative-position bias `[1, heads, L, L]` (shared by all blocks).
    fn position_bias(&self, l: usize) -> Result<Tensor> {
        let nb = self.cfg.relative_attention_num_buckets;
        let maxd = self.cfg.relative_attention_max_distance;
        let mut idx = Vec::with_capacity(l * l);
        for q in 0..l {
            for k in 0..l {
                #[allow(clippy::cast_possible_truncation)] // bucket < num_buckets (32)
                idx.push(relative_bucket(k.cast_signed() - q.cast_signed(), nb, maxd) as u32);
            }
        }
        let idx = Tensor::from_vec(idx, l * l, &Device::Cpu)?;
        let v = self.rel_bias.index_select(&idx, 0)?; // [L·L, heads]
        v.reshape((l, l, self.cfg.num_heads))?
            .permute((2, 0, 1))?
            .unsqueeze(0)?
            .contiguous()
    }
}

/// T5's bidirectional bucket for `rel = key − query`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
// Bucket arithmetic on small non-negative integers, as in transformers' T5.
fn relative_bucket(rel: isize, num_buckets: usize, max_distance: usize) -> usize {
    let half = num_buckets / 2;
    let offset = if rel > 0 { half } else { 0 };
    let n = rel.unsigned_abs();
    let max_exact = half / 2;
    let b = if n < max_exact {
        n
    } else {
        let v = (n as f32 / max_exact as f32).log(max_distance as f32 / max_exact as f32)
            * (half - max_exact) as f32;
        (max_exact + v as usize).min(half - 1)
    };
    offset + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_match_transformers() {
        // Reference values from transformers' _relative_position_bucket(bidirectional, 32, 128).
        assert_eq!(relative_bucket(0, 32, 128), 0);
        assert_eq!(relative_bucket(-3, 32, 128), 3);
        assert_eq!(relative_bucket(3, 32, 128), 19);
        assert_eq!(relative_bucket(-8, 32, 128), 8);
        assert_eq!(relative_bucket(-200, 32, 128), 15);
        assert_eq!(relative_bucket(200, 32, 128), 31);
    }
}
