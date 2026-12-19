// Copyright FerrisMind contributors (candle-video, https://github.com/FerrisMind/candle-video).
// Licensed under the Apache License, Version 2.0 (see NOTICE); modified for mbr-videogen.
// Adapted from candle-video c2d209b
// (src/models/ltx_video/weight_format.rs and the unified-file loading of examples/ltx-video).

//! The model directory: finding its files, mapping the unified checkpoint's native names
//! onto the modules' paths, the fingerprint, and building the models.
//!
//! Layout (the `oxide-lab/LTX-Video-0.9.8-2B-distilled` snapshot):
//!
//! ```text
//! ltxv-2b-0.9.8-distilled.safetensors        transformer (model.diffusion_model.*) + VAE (vae.*)
//! text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf
//! text_encoder_gguf/tokenizer.json
//! ```
//!
//! Changes from candle-video: no regex (block indices are parsed by hand), the per-channel
//! statistics the model does not use are dropped, weights are read with the safe streaming
//! loader instead of a memory map, and errors name tensors, never paths.

use std::collections::HashMap;
use std::fs::File;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use mbr_imagegen::LoadError;
use mbr_imagegen::local::parts;
use tokenizers::Tokenizer;

use super::config::Preset;
use super::t5::{T5Config, T5Encoder};
use super::transformer::Transformer;
use super::vae::Vae;

/// The unified checkpoint's file name.
pub const WEIGHTS_FILE: &str = "ltxv-2b-0.9.8-distilled.safetensors";
/// The T5 encoder, relative to the model directory.
pub const T5_FILE: &str = "text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf";
/// The tokenizer, relative to the model directory.
pub const TOKENIZER_FILE: &str = "text_encoder_gguf/tokenizer.json";

/// Which model a tensor belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The transformer (`model.diffusion_model.*`).
    Transformer,
    /// The VAE (`vae.*`).
    Vae,
}

impl Part {
    const fn label(self) -> &'static str {
        match self {
            Self::Transformer => "transformer",
            Self::Vae => "VAE",
        }
    }

    const fn prefix(self) -> &'static str {
        match self {
            Self::Transformer => "model.diffusion_model.",
            Self::Vae => "vae.",
        }
    }
}

/// Native encoder block `i` → its diffusers path (`2k`: stage k, `2k+1`: its downsampler,
/// 8: the mid block).
fn encoder_block(i: usize) -> String {
    match i {
        8 => "encoder.mid_block".to_owned(),
        i if i % 2 == 0 => format!("encoder.down_blocks.{}", i / 2),
        i => format!("encoder.down_blocks.{}.downsamplers.0", i / 2),
    }
}

/// Native decoder block `i` → its diffusers path (0: the mid block, `2k+1`: up block k's
/// upsampler, `2k+2`: up block k).
fn decoder_block(i: usize) -> String {
    match i {
        0 => "decoder.mid_block".to_owned(),
        i if i % 2 == 1 => format!("decoder.up_blocks.{}.upsamplers.0", i / 2),
        i => format!("decoder.up_blocks.{}", i / 2 - 1),
    }
}

/// Replaces `head.N` at the start of `rest` using `map`.
fn remap_block(rest: &str, head: &str, map: fn(usize) -> String) -> Option<String> {
    let tail = rest.strip_prefix(head)?;
    let (idx, tail) = tail.split_once('.').unwrap_or((tail, ""));
    let idx: usize = idx.parse().ok()?;
    let mapped = map(idx);
    Some(if tail.is_empty() {
        mapped
    } else {
        format!("{mapped}.{tail}")
    })
}

/// Maps a unified-checkpoint name to (model, path in that model's `VarBuilder`).
///
/// `None` for tensors the model does not use. Follows diffusers' `convert_ltx_to_diffusers.py`
/// (`VAE_095_RENAME_DICT`) as candle-video's `KeyRemapper` does.
#[must_use]
pub fn map_name(native: &str) -> Option<(Part, String)> {
    if let Some(rest) = native.strip_prefix(Part::Transformer.prefix()) {
        let path = rest
            .replace("patchify_proj", "proj_in")
            .replace("adaln_single", "time_embed")
            .replace("q_norm", "norm_q")
            .replace("k_norm", "norm_k");
        return Some((Part::Transformer, path));
    }
    let rest = native.strip_prefix(Part::Vae.prefix())?;
    match rest {
        "per_channel_statistics.mean-of-means" => {
            return Some((Part::Vae, "latents_mean".to_owned()));
        }
        "per_channel_statistics.std-of-means" => {
            return Some((Part::Vae, "latents_std".to_owned()));
        }
        r if r.starts_with("per_channel_statistics.") => return None,
        _ => {}
    }
    let rest = rest.replace("res_blocks", "resnets");
    let path = remap_block(&rest, "encoder.down_blocks.", encoder_block)
        .or_else(|| remap_block(&rest, "decoder.up_blocks.", decoder_block))
        .unwrap_or(rest)
        .replace("last_time_embedder", "time_embedder")
        .replace("last_scale_shift_table", "scale_shift_table");
    Some((Part::Vae, path))
}

/// The unified-checkpoint name of a module path, the inverse of [`map_name`] (for fixtures
/// and error messages).
#[must_use]
pub fn native_name(part: Part, path: &str) -> String {
    let body = match part {
        Part::Transformer => path
            .replace("proj_in", "patchify_proj")
            .replace("time_embed", "adaln_single")
            .replace("norm_q", "q_norm")
            .replace("norm_k", "k_norm"),
        Part::Vae => match path {
            "latents_mean" => "per_channel_statistics.mean-of-means".to_owned(),
            "latents_std" => "per_channel_statistics.std-of-means".to_owned(),
            p => vae_native(p),
        },
    };
    format!("{}{body}", part.prefix())
}

fn vae_native(path: &str) -> String {
    let p = path.replace("resnets", "res_blocks");
    let block = |t: &str| -> (usize, String) {
        let (k, t) = t.split_once('.').unwrap_or((t, ""));
        (k.parse().unwrap_or(0), t.to_owned())
    };
    let p = p
        .strip_prefix("encoder.mid_block")
        .map(|t| format!("encoder.down_blocks.8{t}"))
        .or_else(|| {
            p.strip_prefix("decoder.mid_block")
                .map(|t| format!("decoder.up_blocks.0{t}"))
        })
        .or_else(|| {
            p.strip_prefix("encoder.down_blocks.").map(|t| {
                let (k, t) = block(t);
                t.strip_prefix("downsamplers.0").map_or_else(
                    || format!("encoder.down_blocks.{}.{t}", 2 * k),
                    |t| format!("encoder.down_blocks.{}{t}", 2 * k + 1),
                )
            })
        })
        .or_else(|| {
            p.strip_prefix("decoder.up_blocks.").map(|t| {
                let (k, t) = block(t);
                t.strip_prefix("upsamplers.0").map_or_else(
                    || format!("decoder.up_blocks.{}.{t}", 2 * k + 2),
                    |t| format!("decoder.up_blocks.{}{t}", 2 * k + 1),
                )
            })
        })
        .unwrap_or_else(|| p.clone());
    if p.starts_with("decoder.") {
        p.replace("decoder.time_embedder", "decoder.last_time_embedder")
            .replace(
                "decoder.scale_shift_table",
                "decoder.last_scale_shift_table",
            )
    } else {
        p
    }
}

/// Splits a unified checkpoint into (transformer, VAE) tensors keyed by module path.
#[must_use]
pub fn split_unified<S: BuildHasher>(
    tensors: HashMap<String, Tensor, S>,
) -> (HashMap<String, Tensor>, HashMap<String, Tensor>) {
    let (mut tr, mut vae) = (HashMap::new(), HashMap::new());
    for (name, t) in tensors {
        match map_name(&name) {
            Some((Part::Transformer, p)) => {
                tr.insert(p, t);
            }
            Some((Part::Vae, p)) => {
                vae.insert(p, t);
            }
            None => {}
        }
    }
    (tr, vae)
}

/// A building error as a [`LoadError`] naming the tensor (by its checkpoint name), never a
/// file path.
fn build_error(part: Part, e: &candle_core::Error) -> LoadError {
    use candle_core::Error as E;
    match e {
        E::CannotFindTensor { path } => {
            LoadError::BadWeights(format!("tensor {} is missing", native_name(part, path)))
        }
        E::WithBacktrace { inner, .. } | E::Context { inner, .. } | E::WithPath { inner, .. } => {
            build_error(part, inner)
        }
        E::UnexpectedShape { msg, .. } => {
            LoadError::BadWeights(format!("{} weights: {msg}", part.label()))
        }
        E::Msg(m) => LoadError::BadWeights(format!("{} weights: {m}", part.label())),
        other => LoadError::Device(other.to_string()),
    }
}

/// Builds the transformer and the VAE from a unified checkpoint's tensors.
///
/// # Errors
/// [`LoadError::BadWeights`] naming a missing or misshapen tensor; [`LoadError::Device`].
pub fn build_models<S: BuildHasher>(
    tensors: HashMap<String, Tensor, S>,
    preset: &Preset,
    dtype: DType,
    device: &Device,
) -> Result<(Transformer, Vae), LoadError> {
    let (tr, vae) = split_unified(tensors);
    let vb = VarBuilder::from_tensors(tr, dtype, device);
    let transformer = Transformer::new(&preset.transformer, &vb)
        .map_err(|e| build_error(Part::Transformer, &e))?;
    let vb = VarBuilder::from_tensors(vae, dtype, device);
    let vae = Vae::new(&preset.vae, &vb).map_err(|e| build_error(Part::Vae, &e))?;
    Ok((transformer, vae))
}

/// The files of a model directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    /// The directory.
    pub root: PathBuf,
    /// The unified transformer + VAE checkpoint.
    pub weights: PathBuf,
    /// The T5 encoder GGUF.
    pub text_encoder: PathBuf,
    /// The tokenizer.
    pub tokenizer: PathBuf,
}

impl ModelFiles {
    /// Finds the files under `dir`. Touches only file metadata.
    ///
    /// # Errors
    /// [`LoadError::MissingFile`] with `"transformer weights"`, `"text encoder"` or
    /// `"tokenizer"`.
    pub fn locate(dir: &Path) -> Result<Self, LoadError> {
        let weights = dir.join(WEIGHTS_FILE);
        if !weights.is_file() {
            return Err(LoadError::MissingFile("transformer weights"));
        }
        let text_encoder = dir.join(T5_FILE);
        if !text_encoder.is_file() {
            return Err(LoadError::MissingFile("text encoder"));
        }
        let tokenizer = dir.join(TOKENIZER_FILE);
        if !tokenizer.is_file() {
            return Err(LoadError::MissingFile("tokenizer"));
        }
        Ok(Self {
            root: dir.to_path_buf(),
            weights,
            text_encoder,
            tokenizer,
        })
    }

    /// SHA-256 (hex) of the checkpoint's relative name, size and header
    /// (`parts::fingerprint`); reads only the header.
    ///
    /// # Errors
    /// [`LoadError::BadWeights`] for a file that is not valid safetensors.
    pub fn fingerprint(&self) -> Result<String, LoadError> {
        parts::fingerprint(&self.root, std::slice::from_ref(&self.weights))
    }

    /// Loads the checkpoint onto `device` as `dtype` (one tensor at a time) and builds the
    /// transformer and the VAE (encoder and decoder).
    ///
    /// # Errors
    /// [`LoadError::BadWeights`] for an unreadable file or a missing or misshapen tensor;
    /// [`LoadError::Device`].
    pub fn load_models(
        &self,
        preset: &Preset,
        dtype: DType,
        device: &Device,
    ) -> Result<(Transformer, Vae), LoadError> {
        let (tensors, _peak) =
            parts::load_tensors(std::slice::from_ref(&self.weights), dtype, device)?;
        build_models(tensors, preset, dtype, device)
    }

    /// Loads T5-XXL (quantised, kept on the CPU) and its tokenizer.
    ///
    /// # Errors
    /// [`LoadError::BadWeights`] for an unreadable or incomplete file.
    pub fn load_text_encoder(&self) -> Result<(T5Encoder, Tokenizer), LoadError> {
        let mut f = File::open(&self.text_encoder).map_err(|_| {
            LoadError::BadWeights("the text encoder could not be opened".to_owned())
        })?;
        let t5 =
            T5Encoder::read(&mut f, T5Config::t5_xxl(), &Device::Cpu).map_err(|e| match e {
                candle_core::Error::CannotFindTensor { path } => {
                    LoadError::BadWeights(format!("text encoder tensor {path} is missing"))
                }
                _ => LoadError::BadWeights("the text encoder could not be read".to_owned()),
            })?;
        let tok = Tokenizer::from_file(&self.tokenizer)
            .map_err(|_| LoadError::BadWeights("the tokenizer could not be read".to_owned()))?;
        Ok((t5, tok))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_names_map_and_invert() {
        for (native, part, path) in [
            (
                "model.diffusion_model.patchify_proj.weight",
                Part::Transformer,
                "proj_in.weight",
            ),
            (
                "model.diffusion_model.transformer_blocks.3.attn1.q_norm.weight",
                Part::Transformer,
                "transformer_blocks.3.attn1.norm_q.weight",
            ),
            (
                "model.diffusion_model.adaln_single.emb.timestep_embedder.linear_1.bias",
                Part::Transformer,
                "time_embed.emb.timestep_embedder.linear_1.bias",
            ),
            (
                "vae.encoder.down_blocks.8.res_blocks.1.conv2.conv.weight",
                Part::Vae,
                "encoder.mid_block.resnets.1.conv2.conv.weight",
            ),
            (
                "vae.encoder.down_blocks.5.conv.conv.bias",
                Part::Vae,
                "encoder.down_blocks.2.downsamplers.0.conv.conv.bias",
            ),
            (
                "vae.decoder.up_blocks.0.time_embedder.timestep_embedder.linear_1.weight",
                Part::Vae,
                "decoder.mid_block.time_embedder.timestep_embedder.linear_1.weight",
            ),
            (
                "vae.decoder.up_blocks.3.conv.conv.weight",
                Part::Vae,
                "decoder.up_blocks.1.upsamplers.0.conv.conv.weight",
            ),
            (
                "vae.decoder.up_blocks.6.res_blocks.4.scale_shift_table",
                Part::Vae,
                "decoder.up_blocks.2.resnets.4.scale_shift_table",
            ),
            (
                "vae.decoder.last_time_embedder.timestep_embedder.linear_2.bias",
                Part::Vae,
                "decoder.time_embedder.timestep_embedder.linear_2.bias",
            ),
            (
                "vae.decoder.last_scale_shift_table",
                Part::Vae,
                "decoder.scale_shift_table",
            ),
            (
                "vae.per_channel_statistics.std-of-means",
                Part::Vae,
                "latents_std",
            ),
        ] {
            assert_eq!(map_name(native), Some((part, path.to_owned())), "{native}");
            assert_eq!(native_name(part, path), native, "{path}");
        }
        assert_eq!(map_name("vae.per_channel_statistics.channel"), None);
        assert_eq!(map_name("text_encoders.foo"), None);
    }
}
