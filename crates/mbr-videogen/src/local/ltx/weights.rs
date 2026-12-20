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
//! ltxv-13b-0.9.8-distilled-fp8.safetensors   the 13B, same layout (optional; spec 026)
//! text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf
//! text_encoder_gguf/tokenizer.json
//! ```
//!
//! Changes from candle-video: no regex (block indices are parsed by hand), the per-channel
//! statistics the model does not use are dropped, weights are read with the safe streaming
//! loader instead of a memory map, and errors name tensors, never paths.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use mbr_imagegen::LoadError;
use mbr_imagegen::local::parts;
use tokenizers::Tokenizer;

use super::super::variant::Variant;
use super::config::Preset;
use super::t5::{T5Config, T5Encoder};
use super::transformer::{Fp8Weights, Transformer};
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

/// Whether `path` is one of a transformer block's linear weights, the only tensors stored as
/// fp8 in the official 13B checkpoint.
fn is_block_linear_weight(path: &str) -> bool {
    const LINEARS: [&str; 10] = [
        "attn1.to_q.weight",
        "attn1.to_k.weight",
        "attn1.to_v.weight",
        "attn1.to_out.0.weight",
        "attn2.to_q.weight",
        "attn2.to_k.weight",
        "attn2.to_v.weight",
        "attn2.to_out.0.weight",
        "ff.net.0.proj.weight",
        "ff.net.2.weight",
    ];
    path.strip_prefix("transformer_blocks.")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(idx, tail)| idx.parse::<usize>().is_ok() && LINEARS.contains(&tail))
}

/// The transformer tensors kept as fp8 bytes (`u8`), checked: only block linear weights may be
/// fp8, and the VAE none.
fn fp8_paths(
    tr: &HashMap<String, Tensor>,
    vae: &HashMap<String, Tensor>,
) -> Result<HashSet<String>, LoadError> {
    if let Some(path) = vae
        .iter()
        .find(|(_, t)| t.dtype() == DType::U8)
        .map(|(p, _)| p)
    {
        return Err(LoadError::BadWeights(format!(
            "tensor {} is fp8, which the VAE does not support",
            native_name(Part::Vae, path)
        )));
    }
    let mut paths = HashSet::new();
    for (path, t) in tr {
        if t.dtype() != DType::U8 {
            continue;
        }
        if !is_block_linear_weight(path) {
            return Err(LoadError::BadWeights(format!(
                "tensor {} is fp8, which is only supported for block linear weights",
                native_name(Part::Transformer, path)
            )));
        }
        paths.insert(path.clone());
    }
    Ok(paths)
}

/// Builds the transformer and the VAE from a unified checkpoint's tensors. Block linear
/// weights may be fp8 bytes (`u8`, from `parts::load_tensors_raw_fp8`); they are converted
/// per layer when it runs.
///
/// # Errors
/// [`LoadError::BadWeights`] naming a missing or misshapen tensor, or an fp8 tensor that is
/// not a block linear weight; [`LoadError::Device`].
pub fn build_models<S: BuildHasher>(
    tensors: HashMap<String, Tensor, S>,
    preset: &Preset,
    dtype: DType,
    device: &Device,
) -> Result<(Transformer, Vae), LoadError> {
    let (tr, vae) = split_unified(tensors);
    let fp8 = Fp8Weights::new(fp8_paths(&tr, &vae)?, device)
        .map_err(|e| LoadError::Device(e.to_string()))?;
    let vb = VarBuilder::from_tensors(tr, dtype, device);
    let transformer = Transformer::new(&preset.transformer, &vb, &fp8)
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
    /// The 2B's unified transformer + VAE checkpoint, when present.
    pub weights_2b: Option<PathBuf>,
    /// The 13B's unified checkpoint, when present.
    pub weights_13b: Option<PathBuf>,
    /// The T5 encoder GGUF.
    pub text_encoder: PathBuf,
    /// The tokenizer.
    pub tokenizer: PathBuf,
}

impl ModelFiles {
    /// Finds the files under `dir`: `required`'s weights, the text encoder and the tokenizer
    /// must be there; the other model's weights are noted if present. Touches only file
    /// metadata.
    ///
    /// # Errors
    /// [`LoadError::MissingFile`] with `"transformer weights"` (2B),
    /// `"13B transformer weights"`, `"text encoder"` or `"tokenizer"`.
    pub fn locate(dir: &Path, required: Variant) -> Result<Self, LoadError> {
        let found = |v: Variant| Some(dir.join(v.weights_file())).filter(|p| p.is_file());
        let (weights_2b, weights_13b) = (found(Variant::Ltx2b), found(Variant::Ltx13b));
        let have = match required {
            Variant::Ltx2b => weights_2b.is_some(),
            Variant::Ltx13b => weights_13b.is_some(),
        };
        if !have {
            return Err(LoadError::MissingFile(required.missing_label()));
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
            weights_2b,
            weights_13b,
            text_encoder,
            tokenizer,
        })
    }

    /// `variant`'s weights file, if it was found.
    #[must_use]
    pub const fn weights(&self, variant: Variant) -> Option<&PathBuf> {
        match variant {
            Variant::Ltx2b => self.weights_2b.as_ref(),
            Variant::Ltx13b => self.weights_13b.as_ref(),
        }
    }

    fn require(&self, variant: Variant) -> Result<&PathBuf, LoadError> {
        self.weights(variant)
            .ok_or_else(|| LoadError::MissingFile(variant.missing_label()))
    }

    /// SHA-256 (hex) of `variant`'s checkpoint: relative name, size and header
    /// (`parts::fingerprint`); reads only the header.
    ///
    /// # Errors
    /// [`LoadError::MissingFile`] when that model's file is absent; [`LoadError::BadWeights`]
    /// for a file that is not valid safetensors.
    pub fn fingerprint(&self, variant: Variant) -> Result<String, LoadError> {
        let weights = self.require(variant)?;
        parts::fingerprint(&self.root, std::slice::from_ref(weights))
    }

    /// Loads `variant`'s checkpoint onto `device` (one tensor at a time; fp8 weights stay as
    /// bytes, everything else becomes `dtype`) and builds the transformer and the VAE.
    ///
    /// # Errors
    /// [`LoadError::MissingFile`] when that model's file is absent; [`LoadError::BadWeights`]
    /// for an unreadable file or a missing or misshapen tensor; [`LoadError::Device`].
    pub fn load_models(
        &self,
        variant: Variant,
        preset: &Preset,
        dtype: DType,
        device: &Device,
    ) -> Result<(Transformer, Vae), LoadError> {
        let weights = self.require(variant)?;
        let (tensors, _peak) =
            parts::load_tensors_raw_fp8(std::slice::from_ref(weights), dtype, device)?;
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

    #[test]
    fn only_block_linear_weights_may_be_fp8() {
        assert!(is_block_linear_weight(
            "transformer_blocks.47.attn2.to_out.0.weight"
        ));
        assert!(is_block_linear_weight(
            "transformer_blocks.0.ff.net.0.proj.weight"
        ));
        assert!(!is_block_linear_weight(
            "transformer_blocks.0.attn1.to_q.bias"
        ));
        assert!(!is_block_linear_weight(
            "transformer_blocks.x.ff.net.2.weight"
        ));
        assert!(!is_block_linear_weight("proj_in.weight"));
        let byte = |dt| Tensor::zeros(2, dt, &Device::Cpu).expect("t");
        let tr = HashMap::from([
            (
                "transformer_blocks.3.attn1.to_q.weight".to_owned(),
                byte(DType::U8),
            ),
            ("proj_in.weight".to_owned(), byte(DType::F32)),
        ]);
        let none = HashMap::new();
        assert_eq!(fp8_paths(&tr, &none).expect("ok").len(), 1);
        let bad = HashMap::from([("proj_in.weight".to_owned(), byte(DType::U8))]);
        let err = fp8_paths(&bad, &none).expect_err("not a block linear");
        assert!(
            matches!(&err, LoadError::BadWeights(m) if m.contains("model.diffusion_model.patchify_proj.weight")),
            "{err:?}"
        );
        let vae = HashMap::from([("latents_mean".to_owned(), byte(DType::U8))]);
        assert!(matches!(
            fp8_paths(&none, &vae),
            Err(LoadError::BadWeights(_))
        ));
    }

    #[test]
    fn locate_requires_only_the_asked_for_model() {
        let dir = tempfile::tempdir().expect("tmp");
        let d = dir.path();
        std::fs::create_dir_all(d.join("text_encoder_gguf")).expect("mkdir");
        for f in [WEIGHTS_FILE, T5_FILE, TOKENIZER_FILE] {
            std::fs::write(d.join(f), b"x").expect("write");
        }
        let files = ModelFiles::locate(d, Variant::Ltx2b).expect("2B present");
        assert!(files.weights(Variant::Ltx13b).is_none());
        assert_eq!(
            ModelFiles::locate(d, Variant::Ltx13b),
            Err(LoadError::MissingFile("13B transformer weights"))
        );
        std::fs::write(d.join(Variant::Ltx13b.weights_file()), b"x").expect("write");
        let files = ModelFiles::locate(d, Variant::Ltx13b).expect("13B present");
        assert!(files.weights(Variant::Ltx2b).is_some());
    }
}
