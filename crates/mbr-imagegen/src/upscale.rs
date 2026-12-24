//! Tiled upscale-and-refine on a [`LocalGenerator`]'s models (feature `upscale`).
//!
//! Each stage at most doubles the picture: a Lanczos resize, a tiled encode, noise up to the
//! [`RefineStrength`]'s point in the schedule, then the tail of the schedule run over
//! overlapping 1024-pixel tiles whose predictions are blended before every step (so tiles
//! agree and no seams appear), and a tiled decode. Measured on an RTX 3090 Ti: 1024 → 4096 in
//! about 2½ minutes and 1024 → 8192 in about 9 minutes, under 23 GB.

use std::io::Cursor;
use std::sync::Arc;

use bytes::Bytes;
use candle_core::{DType, Device, Tensor};
use image::RgbImage;
use image::imageops::FilterType;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::local::generator::{Inner, Job};
use crate::local::pipeline::{LATENT_CHANNELS, Models, Stop, VAE_SCALE, check, encode_png, noise};
use crate::local::schedule::sigmas;
use crate::local::settings::SIZE_STEP;
use crate::local::tiles::TileLayout;
use crate::{GenerateError, GeneratedImage, LocalGenerator, RefineStrength, Result};

/// The largest upscale target side by default, in pixels.
pub const MAX_UPSCALE_SIZE: u32 = 8192;
/// Refine tile side, in latent pixels (1024 image pixels: the model's native size).
const REFINE_TILE: usize = 128;
/// Refine tile overlap, in latent pixels.
const REFINE_OVERLAP: usize = 32;
/// VAE encode and decode tile side and overlap, in latent pixels.
const VAE_TILE: usize = 96;
const VAE_OVERLAP: usize = 16;
/// How far the target's aspect ratio may differ from the input's.
const ASPECT_TOLERANCE: f64 = 0.01;

/// One upscale: the input picture, the target size and how to refine.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UpscaleRequest {
    /// The input picture (PNG or JPEG).
    pub image: Bytes,
    /// Target width in pixels.
    pub width: u32,
    /// Target height in pixels.
    pub height: u32,
    /// The description of the whole picture.
    pub prompt: String,
    /// What each tile is refined towards; defaults to `prompt`. A description of texture and
    /// style without the subject avoids tiles growing a copy of it.
    pub refine_prompt: Option<String>,
    /// How much each stage may change the picture.
    pub strength: RefineStrength,
    /// Noise seed; random when `None`.
    pub seed: Option<u64>,
    /// Largest PNG accepted, in bytes (default 256 MiB).
    pub max_bytes: u64,
    /// A label for traces.
    pub run_label: String,
}

impl std::fmt::Debug for UpscaleRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpscaleRequest")
            .field("image_bytes", &self.image.len())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("prompt_chars", &self.prompt.chars().count())
            .field("refine_prompt", &self.refine_prompt.is_some())
            .field("strength", &self.strength)
            .field("seed", &self.seed)
            .field("max_bytes", &self.max_bytes)
            .field("run_label", &self.run_label)
            .finish()
    }
}

impl UpscaleRequest {
    /// Upscale `image` to `width` × `height`, refining towards `prompt`.
    #[must_use]
    pub fn new(image: Bytes, width: u32, height: u32, prompt: impl Into<String>) -> Self {
        Self {
            image,
            width,
            height,
            prompt: prompt.into(),
            refine_prompt: None,
            strength: RefineStrength::default(),
            seed: None,
            max_bytes: 256 << 20,
            run_label: String::new(),
        }
    }

    /// How much each stage may change the picture (default [`RefineStrength::Medium`]).
    #[must_use]
    pub const fn strength(mut self, strength: RefineStrength) -> Self {
        self.strength = strength;
        self
    }

    /// What each tile is refined towards, instead of the whole picture's description.
    #[must_use]
    pub fn refine_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.refine_prompt = Some(prompt.into());
        self
    }

    /// A fixed noise seed.
    #[must_use]
    pub const fn seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// The largest PNG accepted, in bytes.
    #[must_use]
    pub const fn max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// A label for traces.
    #[must_use]
    pub fn run_label(mut self, label: impl Into<String>) -> Self {
        self.run_label = label.into();
        self
    }
}

/// The stage sizes from `input` to `target`: each at most doubles, every size is a multiple
/// of 16, and the last is exactly `target`.
pub(crate) fn stage_plan(input: (u32, u32), target: (u32, u32)) -> Vec<(u32, u32)> {
    let round = |v: f64| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // positive, < 2^32
        let px = (v / f64::from(SIZE_STEP)).round() as u32;
        px.max(1) * SIZE_STEP
    };
    let (tw, th) = target;
    let mut out = Vec::new();
    let mut w = input.0;
    loop {
        let next = w.saturating_mul(2);
        if next >= tw {
            out.push(target);
            return out;
        }
        let nw = round(f64::from(next));
        let nh = round(f64::from(nw) * f64::from(th) / f64::from(tw));
        out.push((nw, nh));
        w = nw;
    }
}

/// Checks the target against the input's size and the limit.
pub(crate) fn validate_target(input: (u32, u32), target: (u32, u32), max: u32) -> Result<()> {
    let bad = Err(GenerateError::Invalid("upscale target"));
    let (iw, ih) = input;
    let (tw, th) = target;
    if iw == 0 || ih == 0 || tw <= iw || th <= ih {
        return bad;
    }
    if !tw.is_multiple_of(SIZE_STEP) || !th.is_multiple_of(SIZE_STEP) || tw > max || th > max {
        return bad;
    }
    let (ai, at) = (f64::from(iw) / f64::from(ih), f64::from(tw) / f64::from(th));
    if (ai - at).abs() / ai > ASPECT_TOLERANCE {
        return bad;
    }
    Ok(())
}

/// The input picture's size, read from its header.
fn input_size(bytes: &[u8]) -> Result<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .ok_or_else(|| GenerateError::BadOutput("the input is not a picture".to_owned()))
}

/// Upscales pictures with a [`LocalGenerator`]'s models; shares its worker, so an upscale
/// and a generation never run at once (the second returns [`GenerateError::Busy`]).
#[derive(Debug, Clone)]
pub struct Upscaler {
    generator: LocalGenerator,
    max_size: u32,
}

impl LocalGenerator {
    /// An upscaler on this generator's models and worker.
    #[must_use]
    pub fn upscaler(&self) -> Upscaler {
        Upscaler {
            generator: self.clone(),
            max_size: MAX_UPSCALE_SIZE,
        }
    }
}

/// One upscale's work, sent to the worker.
pub(crate) struct UpscaleJob {
    image: Bytes,
    stages: Vec<(u32, u32)>,
    prompt: String,
    entry: usize,
    seed: u64,
    max_bytes: u64,
    pub(crate) cancel: CancellationToken,
    pub(crate) reply: oneshot::Sender<Result<Vec<u8>>>,
}

impl Upscaler {
    /// The largest target side accepted, in pixels (default 8192).
    #[must_use]
    pub const fn max_size(mut self, px: u32) -> Self {
        self.max_size = px;
        self
    }

    /// Upscales `req.image` to the requested size.
    ///
    /// # Errors
    /// `Invalid("upscale target")` when the target is not larger on both sides, not a multiple
    /// of 16, over the limit or of a different shape; `Invalid("strength")` for an entry step
    /// outside the schedule; `BadOutput` for an input that is not a picture or a result over
    /// `max_bytes`; otherwise as [`ImageGenerator::generate`](crate::ImageGenerator::generate).
    pub async fn upscale(
        &self,
        req: UpscaleRequest,
        cancel: CancellationToken,
    ) -> Result<GeneratedImage> {
        let span = tracing::info_span!(
            "imagegen.upscale",
            target_w = req.width,
            target_h = req.height,
            strength = ?req.strength,
            stages = tracing::field::Empty,
            outcome = tracing::field::Empty,
        );
        let inner: Arc<Inner> = Arc::clone(&self.generator.inner);
        let result = async {
            let input = input_size(&req.image)?;
            validate_target(input, (req.width, req.height), self.max_size)?;
            let stages = stage_plan(input, (req.width, req.height));
            tracing::Span::current().record("stages", stages.len());
            let entry = req
                .strength
                .entry_step(inner.steps())
                .ok_or(GenerateError::Invalid("strength"))?;
            let seed = req.seed.unwrap_or_else(crate::random_seed);
            let prompt = req
                .refine_prompt
                .clone()
                .unwrap_or_else(|| req.prompt.clone());
            let png = inner
                .submit(&cancel, |cancel, reply, busy| {
                    Job::Upscale(
                        UpscaleJob {
                            image: req.image.clone(),
                            stages,
                            prompt,
                            entry: entry as usize,
                            seed,
                            max_bytes: req.max_bytes,
                            cancel,
                            reply,
                        },
                        busy,
                    )
                })
                .await?;
            Ok(GeneratedImage {
                bytes: Bytes::from(png),
                content_type: "image/png".to_owned(),
                seed_used: Some(seed),
            })
        };
        let result = tracing::Instrument::instrument(result, span.clone()).await;
        span.record(
            "outcome",
            result.as_ref().map_or_else(GenerateError::code, |_| "ok"),
        );
        result
    }
}

/// Runs an upscale on the worker thread.
pub(crate) fn run(models: &mut Models, job: &UpscaleJob) -> Result<Vec<u8>> {
    let mut go = || -> std::result::Result<Vec<u8>, Stop> {
        let mut img = image::load_from_memory(&job.image)
            .map_err(|_| {
                Stop::Failed(GenerateError::BadOutput(
                    "the input is not a picture".to_owned(),
                ))
            })?
            .to_rgb8();
        let cap = models.encode(&job.prompt, &job.cancel)?;
        let sig = sigmas(models.settings.steps);
        for (stage, &(w, h)) in job.stages.iter().enumerate() {
            check(&job.cancel)?;
            let up = image::imageops::resize(&img, w, h, FilterType::Lanczos3);
            let z0 = encode_tiles(models, &up, &job.cancel)?;
            drop(up);
            let sigma = sig[job.entry];
            let eps = noise(
                job.seed.wrapping_add(stage as u64),
                z0.dims4()?,
                &models.device,
            )?
            .to_dtype(models.dtype)?;
            let x = ((z0 * (1.0 - sigma))? + (eps * sigma)?)?;
            let x = refine(models, &cap, x, &sig[job.entry..], stage, &job.cancel)?;
            let rgb = models.decode_tiles(&x, VAE_TILE, VAE_OVERLAP, &job.cancel)?;
            img = RgbImage::from_raw(w, h, rgb).ok_or_else(|| {
                Stop::Failed(GenerateError::BadOutput(
                    "a stage has the wrong size".to_owned(),
                ))
            })?;
        }
        check(&job.cancel)?;
        let (w, h) = img.dimensions();
        encode_png(img.into_raw(), w, h, job.max_bytes).map_err(Stop::Failed)
    };
    go().map_err(GenerateError::from)
}

/// Encodes a picture to latents in overlapping tiles.
fn encode_tiles(
    models: &Models,
    img: &RgbImage,
    cancel: &CancellationToken,
) -> std::result::Result<Tensor, Stop> {
    let dev = &models.device;
    let (lh, lw) = (
        img.height() as usize / VAE_SCALE,
        img.width() as usize / VAE_SCALE,
    );
    let layout = TileLayout::new(lh, lw, VAE_TILE, VAE_OVERLAP);
    let mut acc = Tensor::zeros((1, LATENT_CHANNELS, lh, lw), DType::F32, dev)?;
    let mut wsum = Tensor::zeros((1, 1, lh, lw), DType::F32, dev)?;
    for t in &layout.tiles {
        check(cancel)?;
        #[allow(clippy::cast_possible_truncation)] // pixel coordinates fit in u32
        let crop = image::imageops::crop_imm(
            img,
            (t.x * VAE_SCALE) as u32,
            (t.y * VAE_SCALE) as u32,
            (t.w * VAE_SCALE) as u32,
            (t.h * VAE_SCALE) as u32,
        )
        .to_image();
        let px = Tensor::from_vec(crop.into_raw(), (t.h * VAE_SCALE, t.w * VAE_SCALE, 3), dev)?
            .permute((2, 0, 1))?
            .unsqueeze(0)?
            .to_dtype(DType::F32)?;
        let px = ((px / 127.5)? - 1.0)?.to_dtype(models.dtype)?;
        let z = models.vae.encode(&px)?.to_dtype(DType::F32)?;
        let m = mask(&layout, t, dev)?;
        acc = (acc + place(&z.broadcast_mul(&m)?, t.y, t.x, lh, lw)?)?;
        wsum = (wsum + place(&m, t.y, t.x, lh, lw)?)?;
    }
    Ok(acc.broadcast_div(&wsum)?.to_dtype(models.dtype)?)
}

/// Runs the schedule tail `sig` (from the entry sigma down to 0) over the whole latent,
/// blending every tile's velocity before each step.
fn refine(
    models: &Models,
    cap: &Tensor,
    mut x: Tensor,
    sig: &[f64],
    stage: usize,
    cancel: &CancellationToken,
) -> std::result::Result<Tensor, Stop> {
    let dev = &models.device;
    let (_, _, lh, lw) = x.dims4()?;
    let layout = TileLayout::new(lh, lw, REFINE_TILE, REFINE_OVERLAP);
    let masks = layout
        .tiles
        .iter()
        .map(|t| mask(&layout, t, dev))
        .collect::<candle_core::Result<Vec<_>>>()?;
    for (step, pair) in sig.windows(2).enumerate() {
        #[allow(clippy::cast_possible_truncation)] // model time is in [0, 1]
        let t = Tensor::new(&[crate::local::schedule::model_time(pair[0]) as f32], dev)?
            .to_dtype(models.dtype)?;
        let mut v = Tensor::zeros((1, LATENT_CHANNELS, lh, lw), DType::F32, dev)?;
        let mut wsum = Tensor::zeros((1, 1, lh, lw), DType::F32, dev)?;
        for (i, (tile, m)) in layout.tiles.iter().zip(&masks).enumerate() {
            check(cancel)?;
            let started = std::time::Instant::now();
            let xt = x
                .narrow(2, tile.y, tile.h)?
                .narrow(3, tile.x, tile.w)?
                .unsqueeze(2)?;
            let pred = models
                .transformer()?
                .forward(&xt, &t, cap)?
                .neg()?
                .squeeze(2)?
                .to_dtype(DType::F32)?;
            v = (v + place(&pred.broadcast_mul(m)?, tile.y, tile.x, lh, lw)?)?;
            wsum = (wsum + place(m, tile.y, tile.x, lh, lw)?)?;
            tracing::debug!(
                target: "imagegen.upscale.tile",
                stage,
                step = step + 1,
                tile = i + 1,
                tiles = layout.tiles.len(),
                ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
        let v = v.broadcast_div(&wsum)?.to_dtype(models.dtype)?;
        x = (x + (v * (pair[1] - pair[0]))?)?;
    }
    Ok(x)
}

/// A tile's blend weights as a (1, 1, h, w) tensor.
fn mask(
    layout: &TileLayout,
    t: &crate::local::tiles::Tile,
    dev: &Device,
) -> candle_core::Result<Tensor> {
    let (rows, cols) = layout.weights(t);
    Tensor::from_vec(rows, (1, 1, t.h, 1), dev)?.broadcast_mul(&Tensor::from_vec(
        cols,
        (1, 1, 1, t.w),
        dev,
    )?)
}

/// `t` (…, th, tw) zero-padded into an (…, h, w) canvas at (y, x).
fn place(
    t: &Tensor,
    top: usize,
    left: usize,
    height: usize,
    width: usize,
) -> candle_core::Result<Tensor> {
    let (_, _, th, tw) = t.dims4()?;
    t.pad_with_zeros(2, top, height - top - th)?
        .pad_with_zeros(3, left, width - left - tw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_double_at_most_and_land_on_the_target() {
        assert_eq!(
            stage_plan((1024, 1024), (4096, 4096)),
            vec![(2048, 2048), (4096, 4096)]
        );
        assert_eq!(
            stage_plan((1024, 1024), (3072, 3072)),
            vec![(2048, 2048), (3072, 3072)]
        );
        assert_eq!(stage_plan((1024, 1024), (2048, 2048)), vec![(2048, 2048)]);
        assert_eq!(
            stage_plan((1024, 1024), (8192, 8192)),
            vec![(2048, 2048), (4096, 4096), (8192, 8192)]
        );
        let plan = stage_plan((768, 1280), (3072, 5120));
        assert_eq!(plan, vec![(1536, 2560), (3072, 5120)]);
        assert!(plan.iter().all(|(w, h)| w % 16 == 0 && h % 16 == 0));
    }

    #[test]
    fn targets_are_checked() {
        let ok = |t| validate_target((1024, 1024), t, MAX_UPSCALE_SIZE);
        assert!(ok((4096, 4096)).is_ok());
        for bad in [
            (1024, 1024),
            (512, 512),
            (4100, 4100),
            (8208, 8208),
            (4096, 2048),
            (4096, 1024),
        ] {
            assert_eq!(
                ok(bad),
                Err(GenerateError::Invalid("upscale target")),
                "{bad:?}"
            );
        }
        assert!(validate_target((768, 1280), (3072, 5120), MAX_UPSCALE_SIZE).is_ok());
    }

    #[test]
    fn undecodable_input_is_bad_output() {
        assert!(matches!(
            input_size(b"not a picture"),
            Err(GenerateError::BadOutput(_))
        ));
        let png =
            crate::local::pipeline::encode_png(vec![0; 3 * 32 * 16], 32, 16, 1 << 20).expect("png");
        assert_eq!(input_size(&png), Ok((32, 16)));
    }

    #[test]
    fn requests_never_debug_their_descriptions() {
        let req = UpscaleRequest::new(Bytes::from_static(b"x"), 2048, 2048, "MARKER-SUBJECT")
            .refine_prompt("MARKER-TEXTURE");
        let text = format!("{req:?}");
        assert!(!text.contains("MARKER"), "{text}");
    }
}
