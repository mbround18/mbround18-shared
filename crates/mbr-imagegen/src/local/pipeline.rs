//! The models and one picture's journey through them: encode, denoise, decode, PNG.
//!
//! Everything here blocks; it runs on the worker thread, never on the async runtime.

use std::io::Cursor;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::z_image::{
    AutoEncoderKL, Config, TextEncoderConfig, VaeConfig, ZImageTextEncoder,
};
use lru::LruCache;
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng as _, SeedableRng as _};
use sha2::{Digest, Sha256};
use tokenizers::Tokenizer;
use tokio_util::sync::CancellationToken;

use super::errors::{LoadError, map_device_error};
use super::schedule::{model_time, sigmas};
use super::settings::{LocalSettings, TextEncoderMode};
use super::tiles::TileLayout;
use super::weights::{fingerprint, load_tensors};
use super::zimage::ZImage;
use crate::GenerateError;

/// The longest description, in tokens, the encoder is given; longer ones are cut.
pub(crate) const MAX_TOKENS: usize = 512;
/// Latent channels.
pub(crate) const LATENT_CHANNELS: usize = 16;
/// Image pixels per latent pixel.
pub(crate) const VAE_SCALE: usize = 8;

/// The model directory's files, found before any device work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelFiles {
    pub(crate) transformer: Vec<PathBuf>,
    pub(crate) vae: Vec<PathBuf>,
    pub(crate) text_encoder: Vec<PathBuf>,
    pub(crate) tokenizer: PathBuf,
}

impl ModelFiles {
    /// Finds the weights in the diffusers layout (`transformer/`, `vae/`, `text_encoder/`,
    /// `tokenizer/tokenizer.json`).
    pub(crate) fn locate(dir: &Path) -> Result<Self, LoadError> {
        let shards = |sub: &str, what: &'static str| -> Result<Vec<PathBuf>, LoadError> {
            let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join(sub))
                .map_err(|_| LoadError::MissingFile(what))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "safetensors"))
                .collect();
            if files.is_empty() {
                return Err(LoadError::MissingFile(what));
            }
            files.sort();
            Ok(files)
        };
        let tokenizer = dir.join("tokenizer").join("tokenizer.json");
        let found = Self {
            transformer: shards("transformer", "transformer weights")?,
            vae: shards("vae", "vae weights")?,
            text_encoder: shards("text_encoder", "text encoder weights")?,
            tokenizer,
        };
        if !found.tokenizer.is_file() {
            return Err(LoadError::MissingFile("tokenizer"));
        }
        Ok(found)
    }

    /// Every weights file, in a fixed order, for the fingerprint.
    fn all(&self) -> Vec<PathBuf> {
        self.transformer
            .iter()
            .chain(&self.vae)
            .chain(&self.text_encoder)
            .cloned()
            .collect()
    }
}

/// Opens the configured device: CUDA with `local-cuda`, the CPU otherwise.
///
/// # Errors
/// [`LoadError::Device`] when the CUDA device cannot be opened.
#[cfg_attr(
    not(feature = "local-cuda"),
    allow(clippy::unnecessary_wraps, clippy::missing_const_for_fn)
)]
pub fn open_device(ordinal: usize) -> Result<Device, LoadError> {
    #[cfg(feature = "local-cuda")]
    {
        Device::new_cuda(ordinal).map_err(|e| LoadError::Device(super::redact_device(&e)))
    }
    #[cfg(not(feature = "local-cuda"))]
    {
        let _ = ordinal;
        Ok(Device::Cpu)
    }
}

/// Why a run stopped early.
#[derive(Debug)]
pub(crate) enum Stop {
    Cancelled,
    Failed(GenerateError),
}

impl From<candle_core::Error> for Stop {
    fn from(e: candle_core::Error) -> Self {
        Self::Failed(map_device_error(&e.to_string()))
    }
}

impl From<Stop> for GenerateError {
    fn from(s: Stop) -> Self {
        match s {
            Stop::Cancelled => Self::Cancelled,
            Stop::Failed(e) => e,
        }
    }
}

/// `Err(Stop::Cancelled)` once the token is cancelled.
pub(crate) fn check(cancel: &CancellationToken) -> Result<(), Stop> {
    if cancel.is_cancelled() {
        Err(Stop::Cancelled)
    } else {
        Ok(())
    }
}

/// The loaded models and their settings; owned by the worker thread.
pub(crate) struct Models {
    pub(crate) device: Device,
    pub(crate) dtype: DType,
    /// `None` before the first job after a release, and while a text encoder that does not fit
    /// beside it runs. [`encode`](Self::encode) loads it.
    transformer: Option<ZImage>,
    /// The text encoder did not fit beside the transformer once, so they take turns.
    take_turns: bool,
    pub(crate) vae: AutoEncoderKL,
    tokenizer: Tokenizer,
    text_encoder: Option<ZImageTextEncoder>,
    files: ModelFiles,
    cache: Option<LruCache<[u8; 32], Tensor>>,
    pub(crate) settings: LocalSettings,
    pub(crate) fingerprint: String,
}

impl Models {
    /// Loads every model the mode keeps resident, checking `cancel` between models. Without
    /// `transformer`, that one is left to the first [`encode`](Self::encode), so the text
    /// encoder runs before it takes most of the memory.
    pub(crate) fn load(
        settings: LocalSettings,
        files: ModelFiles,
        transformer: bool,
        cancel: &CancellationToken,
    ) -> Result<Self, LoadError> {
        let gone = || {
            if cancel.is_cancelled() {
                Err(LoadError::Cancelled)
            } else {
                Ok(())
            }
        };
        let fingerprint = fingerprint(&settings.model_dir, &files.all())?;
        let tokenizer = Tokenizer::from_file(&files.tokenizer)
            .map_err(|_| LoadError::BadWeights("the tokenizer could not be read".to_owned()))?;
        gone()?;
        let device = open_device(settings.device)?;
        let dtype = DType::BF16;
        let vb = |paths: &[PathBuf]| -> Result<VarBuilder<'static>, LoadError> {
            let (tensors, _) = load_tensors(paths, dtype, &device)?;
            Ok(VarBuilder::from_tensors(tensors, dtype, &device))
        };
        let bad = |what: &str| {
            let what = what.to_owned();
            move |e: candle_core::Error| LoadError::BadWeights(format!("{what}: {}", short(&e)))
        };

        let transformer = transformer
            .then(|| load_transformer(&files, dtype, &device))
            .transpose()?;
        gone()?;
        let vae = AutoEncoderKL::new(&VaeConfig::z_image(), vb(&files.vae)?).map_err(bad("vae"))?;
        gone()?;
        let text_encoder = match settings.text_encoder {
            TextEncoderMode::Resident => Some(
                ZImageTextEncoder::new(&TextEncoderConfig::z_image(), vb(&files.text_encoder)?)
                    .map_err(bad("text encoder"))?,
            ),
            TextEncoderMode::PerRequest => None,
        };
        let cache = NonZeroUsize::new(settings.encoding_cache).map(LruCache::new);
        Ok(Self {
            device,
            dtype,
            transformer,
            take_turns: false,
            vae,
            tokenizer,
            text_encoder,
            files,
            cache,
            settings,
            fingerprint,
        })
    }

    /// The image transformer.
    ///
    /// # Errors
    /// A failure when it is not loaded; [`encode`](Self::encode) always leaves it loaded.
    pub(crate) fn transformer(&self) -> Result<&ZImage, Stop> {
        self.transformer
            .as_ref()
            .ok_or(Stop::Failed(GenerateError::Unreachable))
    }

    /// Caption features for `prompt`, from the cache when it has them. Leaves the transformer
    /// loaded, whatever had to move to make room for the text encoder.
    pub(crate) fn encode(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
    ) -> Result<Tensor, Stop> {
        let feats = self.caption(prompt)?;
        if self.transformer.is_none() {
            check(cancel)?;
            let loaded = load_transformer(&self.files, self.dtype, &self.device)
                .map_err(|e| Stop::Failed(load_to_generate(&e)))?;
            self.transformer = Some(loaded);
        }
        Ok(feats)
    }

    /// Unloads the transformer and waits until its memory is really free.
    fn make_room(&mut self) -> Result<(), Stop> {
        self.transformer = None;
        Ok(self.device.synchronize()?)
    }

    fn caption(&mut self, prompt: &str) -> Result<Tensor, Stop> {
        let key: [u8; 32] = Sha256::digest(prompt.as_bytes()).into();
        if let Some(hit) = self.cache.as_mut().and_then(|c| c.get(&key)) {
            return Ok(hit.clone());
        }
        let input = self.tokens(prompt)?;
        if self.take_turns {
            self.make_room()?;
        }
        let feats = match self.run_text_encoder(&input) {
            Err(Stop::Failed(GenerateError::OutOfMemory)) if self.transformer.is_some() => {
                tracing::info!(
                    target: "imagegen.local.take_turns",
                    "the text encoder does not fit beside the image model; loading them in turn"
                );
                self.take_turns = true;
                self.make_room()?;
                self.run_text_encoder(&input)?
            }
            other => other?,
        };
        if let Some(c) = self.cache.as_mut() {
            c.put(key, feats.clone());
        }
        Ok(feats)
    }

    /// `prompt` in the model's chat template, as token ids (1, n).
    fn tokens(&self, prompt: &str) -> Result<Tensor, Stop> {
        let text = format!("<|im_start|>user\n{prompt}<|im_end|>\n<|im_start|>assistant\n");
        let mut ids = self
            .tokenizer
            .encode(text.as_str(), true)
            .map_err(|_| {
                Stop::Failed(GenerateError::Protocol(
                    "the description could not be tokenised".to_owned(),
                ))
            })?
            .get_ids()
            .to_vec();
        if ids.len() > MAX_TOKENS {
            tracing::warn!(
                target: "imagegen.local.truncated",
                tokens = ids.len(),
                limit = MAX_TOKENS,
                "description cut to the encoder's limit"
            );
            ids.truncate(MAX_TOKENS);
        }
        let len = ids.len();
        Ok(Tensor::from_vec(ids, (1, len), &self.device)?)
    }

    fn run_text_encoder(&self, input: &Tensor) -> Result<Tensor, Stop> {
        if let Some(te) = &self.text_encoder {
            return Ok(te.forward(input)?);
        }
        let (tensors, _) = load_tensors(&self.files.text_encoder, self.dtype, &self.device)
            .map_err(|e| Stop::Failed(load_to_generate(&e)))?;
        let vb = VarBuilder::from_tensors(tensors, self.dtype, &self.device);
        let te = ZImageTextEncoder::new(&TextEncoderConfig::z_image(), vb)?;
        Ok(te.forward(input)?)
        // `te` and its weights drop here, before the transformer runs.
    }

    /// Denoises seeded noise into latents (1, 16, H/8, W/8) for `cap`.
    pub(crate) fn denoise(
        &self,
        cap: &Tensor,
        width: u32,
        height: u32,
        seed: u64,
        cancel: &CancellationToken,
    ) -> Result<Tensor, Stop> {
        let transformer = self.transformer()?;
        let (lh, lw) = (height as usize / VAE_SCALE, width as usize / VAE_SCALE);
        let mut x = noise(seed, (1, LATENT_CHANNELS, lh, lw), &self.device)?
            .to_dtype(self.dtype)?
            .unsqueeze(2)?;
        let sig = sigmas(self.settings.steps);
        let steps = self.settings.steps;
        for (i, pair) in sig.windows(2).enumerate() {
            check(cancel)?;
            let started = std::time::Instant::now();
            #[allow(clippy::cast_possible_truncation)] // model time is in [0, 1]
            let t =
                Tensor::new(&[model_time(pair[0]) as f32], &self.device)?.to_dtype(self.dtype)?;
            let v = transformer.forward(&x, &t, cap)?.neg()?;
            x = (x + (v * (pair[1] - pair[0]))?)?;
            tracing::debug!(
                target: "imagegen.local.step",
                step = i + 1,
                steps,
                ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
        Ok(x.squeeze(2)?)
    }

    /// Decodes latents in overlapping tiles, blending on the host; returns RGB8 rows.
    pub(crate) fn decode(
        &self,
        latents: &Tensor,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Stop> {
        let tile = self.settings.decode_tile;
        self.decode_tiles(latents, tile, tile / 4, cancel)
    }

    /// [`decode`](Self::decode) with an explicit tile side and overlap, in latent pixels.
    #[allow(clippy::many_single_char_names)] // pixel-index arithmetic
    pub(crate) fn decode_tiles(
        &self,
        latents: &Tensor,
        tile: usize,
        overlap: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Stop> {
        let (_, _, lh, lw) = latents.dims4()?;
        let layout = TileLayout::new(lh, lw, tile, overlap);
        let (h, w) = (lh * VAE_SCALE, lw * VAE_SCALE);
        let mut acc = vec![0.0_f32; 3 * h * w];
        let mut wsum = vec![0.0_f32; h * w];
        for t in &layout.tiles {
            check(cancel)?;
            let z = latents.narrow(2, t.y, t.h)?.narrow(3, t.x, t.w)?;
            let img = self
                .vae
                .decode(&z)?
                .to_dtype(DType::F32)?
                .to_device(&Device::Cpu)?;
            let px = img.squeeze(0)?.flatten_all()?.to_vec1::<f32>()?;
            let (rows, cols) = layout.weights_scaled(t, VAE_SCALE);
            let (th, tw) = (t.h * VAE_SCALE, t.w * VAE_SCALE);
            let (y0, x0) = (t.y * VAE_SCALE, t.x * VAE_SCALE);
            for (i, r) in rows.iter().enumerate() {
                for (j, c) in cols.iter().enumerate() {
                    let wgt = r * c;
                    let k = (y0 + i) * w + x0 + j;
                    wsum[k] += wgt;
                    for ch in 0..3 {
                        let a = &mut acc[ch * h * w + k];
                        *a = px[ch * th * tw + i * tw + j].mul_add(wgt, *a);
                    }
                }
            }
        }
        Ok(to_rgb8(&acc, &wsum, h, w))
    }
}

/// Blended planar [-1, 1] floats to interleaved RGB8, as candle's `postprocess_image` does
/// (clamp, scale to [0, 255], truncate).
fn to_rgb8(acc: &[f32], wsum: &[f32], h: usize, w: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 * h * w);
    for k in 0..h * w {
        for ch in 0..3 {
            let v = (acc[ch * h * w + k] / wsum[k]).clamp(-1.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // in [0, 255]
            out.push(((v + 1.0) * 127.5) as u8);
        }
    }
    out
}

/// Standard-normal noise from a seeded `ChaCha8` stream (Box–Muller), built on the host so a
/// seed gives the same picture on any device.
///
/// # Errors
/// A device error when the tensor cannot be created on `device`.
pub fn noise(
    seed: u64,
    shape: (usize, usize, usize, usize),
    device: &Device,
) -> candle_core::Result<Tensor> {
    let n = shape.0 * shape.1 * shape.2 * shape.3;
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut out = Vec::with_capacity(n + 1);
    #[allow(clippy::cast_precision_loss)] // 53-bit mantissa from the top bits
    let unit = |r: &mut ChaCha8Rng| ((r.next_u64() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64;
    while out.len() < n {
        let (u1, u2) = (unit(&mut rng), unit(&mut rng));
        let r = (-2.0 * u1.ln()).sqrt();
        let a = std::f64::consts::TAU * u2;
        #[allow(clippy::cast_possible_truncation)]
        {
            out.push((r * a.cos()) as f32);
            out.push((r * a.sin()) as f32);
        }
    }
    out.truncate(n);
    Tensor::from_vec(out, shape, device)
}

/// RGB8 rows to PNG bytes, refused when over `max_bytes`.
pub(crate) fn encode_png(
    rgb: Vec<u8>,
    width: u32,
    height: u32,
    max_bytes: u64,
) -> Result<Vec<u8>, GenerateError> {
    let img = image::RgbImage::from_raw(width, height, rgb).ok_or_else(|| {
        GenerateError::BadOutput("the decoded picture has the wrong size".to_owned())
    })?;
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| GenerateError::BadOutput("the picture could not be encoded".to_owned()))?;
    let png = png.into_inner();
    if png.len() as u64 > max_bytes {
        return Err(GenerateError::BadOutput(
            "the picture is larger than the byte cap".to_owned(),
        ));
    }
    Ok(png)
}

fn load_transformer(
    files: &ModelFiles,
    dtype: DType,
    device: &Device,
) -> Result<ZImage, LoadError> {
    let (tensors, _) = load_tensors(&files.transformer, dtype, device)?;
    let vb = VarBuilder::from_tensors(tensors, dtype, device);
    ZImage::new(&Config::z_image_turbo(), &vb)
        .map_err(|e| LoadError::BadWeights(format!("transformer: {}", short(&e))))
}

/// A load failure during a request (per-request text encoder).
fn load_to_generate(e: &LoadError) -> GenerateError {
    match e {
        LoadError::Device(m) => map_device_error(m),
        other => GenerateError::Protocol(crate::redact(&other.to_string(), &[])),
    }
}

/// The first line of a framework error, cut short; framework errors carry shapes and names,
/// never a description.
fn short(e: &candle_core::Error) -> String {
    crate::redact(e.to_string().lines().next().unwrap_or_default(), &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_seeded_and_standard_normal() {
        let a = noise(7, (1, 16, 32, 32), &Device::Cpu).expect("noise");
        let b = noise(7, (1, 16, 32, 32), &Device::Cpu).expect("noise");
        let c = noise(8, (1, 16, 32, 32), &Device::Cpu).expect("noise");
        let (va, vb, vc) = (
            a.flatten_all().and_then(|t| t.to_vec1::<f32>()).expect("a"),
            b.flatten_all().and_then(|t| t.to_vec1::<f32>()).expect("b"),
            c.flatten_all().and_then(|t| t.to_vec1::<f32>()).expect("c"),
        );
        assert_eq!(va, vb);
        assert_ne!(va, vc);
        #[allow(clippy::cast_precision_loss)]
        let n = va.len() as f64;
        let mean = va.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        let var = va
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n;
        assert!(mean.abs() < 0.05, "mean {mean}");
        assert!((var - 1.0).abs() < 0.05, "variance {var}");
    }

    #[test]
    fn png_respects_the_byte_cap() {
        let rgb = vec![128_u8; 3 * 16 * 16];
        let png = encode_png(rgb.clone(), 16, 16, 1 << 20).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(matches!(
            encode_png(rgb, 16, 16, 10),
            Err(GenerateError::BadOutput(_))
        ));
    }

    #[test]
    fn blending_divides_by_the_weight_sum() {
        // One pixel seen by two tiles at weights 0.25 and 0.75, both saying 0.0 -> 127.
        let acc = vec![0.0; 3];
        let rgb = to_rgb8(&acc, &[1.0], 1, 1);
        assert_eq!(rgb, vec![127, 127, 127]);
        let rgb = to_rgb8(&[1.0, -1.0, 4.0], &[1.0], 1, 1);
        assert_eq!(rgb, vec![255, 0, 255]);
    }

    #[test]
    fn locate_names_the_missing_part() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            ModelFiles::locate(dir.path()),
            Err(LoadError::MissingFile("transformer weights"))
        );
        for sub in ["transformer", "vae", "text_encoder"] {
            std::fs::create_dir(dir.path().join(sub)).expect("mkdir");
            std::fs::write(dir.path().join(sub).join("a.safetensors"), b"").expect("touch");
        }
        assert_eq!(
            ModelFiles::locate(dir.path()),
            Err(LoadError::MissingFile("tokenizer"))
        );
        std::fs::create_dir(dir.path().join("tokenizer")).expect("mkdir");
        std::fs::write(dir.path().join("tokenizer/tokenizer.json"), b"{}").expect("touch");
        let files = ModelFiles::locate(dir.path()).expect("found");
        assert_eq!(files.transformer.len(), 1);
    }
}

/// Needs the real model files: `MBR_IMAGEGEN_MODEL_DIR=... cargo test -- --ignored tokenizer`.
#[cfg(test)]
mod model_dir_tests {
    use super::*;

    #[test]
    #[ignore = "needs MBR_IMAGEGEN_MODEL_DIR"]
    fn tokenizer_loads_and_splits_chat_markers_without_a_c_regex_engine() {
        let Some(dir) = std::env::var_os("MBR_IMAGEGEN_MODEL_DIR") else {
            return;
        };
        let files = ModelFiles::locate(Path::new(&dir)).expect("model files");
        let tok = Tokenizer::from_file(&files.tokenizer).expect("tokenizer");
        let text = "<|im_start|>user\na crowned stag in a misty forest, 35mm photo<|im_end|>\n<|im_start|>assistant\n";
        let ids = tok.encode(text, true).expect("encode").get_ids().to_vec();
        assert_eq!(
            ids.first(),
            Some(&151_644),
            "<|im_start|> is one special token"
        );
        assert!(ids.contains(&151_645), "<|im_end|> is one special token");
        assert!(ids.len() < 40, "{} tokens", ids.len());
    }
}
