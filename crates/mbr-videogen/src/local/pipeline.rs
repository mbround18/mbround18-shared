//! One clip on the worker thread: encode the description, denoise, decode, encode the MP4.
//!
//! Prompt→video starts from seeded noise. Image→video (research R4) encodes the prepared
//! picture as latent frame 0, gives its tokens timestep 0 and lightly re-noises them before
//! every step, and puts them back after every step, so the first frame stays the picture.

use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::time::Instant;

use bytes::Bytes;
use candle_core::{DType, Device, IndexOp, Tensor};
use lru::LruCache;
use mbr_imagegen::local::parts::{map_device_error, noise, open_device};
use mbr_imagegen::{GenerateError, LoadError};
use sha2::{Digest, Sha256};
use tokenizers::Tokenizer;
use tokio_util::sync::CancellationToken;

use super::encode::{RgbFrame, encode_mp4};
use super::input::prepare_image;
use super::ltx::config::Preset;
use super::ltx::scheduler::Scheduler;
use super::ltx::t5::T5Encoder;
use super::ltx::transformer::{Transformer, video_coords};
use super::ltx::vae::Vae;
pub(crate) use super::ltx::weights::ModelFiles;
use super::ltx::{LatentShape, pack_latents, unpack_latents};
use super::settings::LocalSettings;
use super::variant::Variant;
use crate::{GeneratedClip, Result, VideoError, VideoRequest, VideoTier, crossfade_loop};

/// The frame rate the model is conditioned on; the clip is written at the request's `fps`.
const MODEL_FPS: f64 = 24.0;

/// Why a run stopped early.
enum Stop {
    Cancelled,
    Failed(VideoError),
}

impl From<candle_core::Error> for Stop {
    fn from(e: candle_core::Error) -> Self {
        Self::Failed(video_error(map_device_error(&e.to_string())))
    }
}

impl From<VideoError> for Stop {
    fn from(e: VideoError) -> Self {
        Self::Failed(e)
    }
}

impl From<Stop> for VideoError {
    fn from(s: Stop) -> Self {
        match s {
            Stop::Cancelled => Self::Cancelled,
            Stop::Failed(e) => e,
        }
    }
}

/// The image port's device-error mapping, as this port's error.
fn video_error(e: GenerateError) -> VideoError {
    match e {
        GenerateError::OutOfMemory => VideoError::OutOfMemory,
        GenerateError::Unreachable => VideoError::Unreachable,
        GenerateError::Protocol(m) | GenerateError::BadOutput(m) | GenerateError::Refused(m) => {
            VideoError::Protocol(m)
        }
        other => VideoError::Protocol(other.code().to_owned()),
    }
}

/// `Err(Stop::Cancelled)` once the token is cancelled.
fn check(cancel: &CancellationToken) -> std::result::Result<(), Stop> {
    if cancel.is_cancelled() {
        Err(Stop::Cancelled)
    } else {
        Ok(())
    }
}

fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A description's T5 encoding and mask, on the CPU.
#[derive(Clone)]
struct Encoding {
    text: Tensor,
    mask: Tensor,
}

/// The transformer and the VAE, on the device.
struct DeviceModels {
    variant: Variant,
    transformer: Transformer,
    vae: Vae,
}

/// The loaded models. One model's transformer and VAE live on the device and are dropped by
/// [`release`](Self::release), or swapped for the other model's when a job asks for it; T5,
/// its tokenizer and the encoding cache stay on the CPU and serve both models, so neither a
/// release nor a switch costs a text-encoder reload.
pub(crate) struct Models {
    device: Device,
    dtype: DType,
    /// The preset of the model on the device (or last on it).
    preset: Preset,
    files: ModelFiles,
    gpu: Option<DeviceModels>,
    t5: T5Encoder,
    tokenizer: Tokenizer,
    encodings: Option<LruCache<[u8; 32], Encoding>>,
    fingerprint: String,
}

impl Models {
    /// Opens the device and loads `variant` and the text encoder.
    pub(crate) fn load(
        settings: &LocalSettings,
        files: &ModelFiles,
        variant: Variant,
        cancel: &CancellationToken,
    ) -> std::result::Result<Self, LoadError> {
        let cancelled = || {
            if cancel.is_cancelled() {
                Err(LoadError::Cancelled)
            } else {
                Ok(())
            }
        };
        cancelled()?;
        let fingerprint = files.fingerprint(variant)?;
        let device = open_device(settings.device)?;
        let dtype = if device.is_cuda() {
            DType::BF16
        } else {
            DType::F32
        };
        let preset = variant.preset();
        cancelled()?;
        let (transformer, vae) = files.load_models(variant, &preset, dtype, &device)?;
        cancelled()?;
        let (t5, tokenizer) = files.load_text_encoder()?;
        Ok(Self {
            device,
            dtype,
            preset,
            files: files.clone(),
            gpu: Some(DeviceModels {
                variant,
                transformer,
                vae,
            }),
            t5,
            tokenizer,
            encodings: NonZeroUsize::new(settings.encoding_cache).map(LruCache::new),
            fingerprint,
        })
    }

    /// The weights' fingerprint, hex.
    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Drops the device models and waits for the device to free their memory. The next clip
    /// loads them again; T5 and the encoding cache are kept.
    pub(crate) fn release(&mut self) {
        if self.gpu.take().is_some() {
            let _ = self.device.synchronize();
        }
    }

    /// `variant`'s device models: loaded again if they were released, or swapped in for the
    /// other model's (which are dropped first, so the two are never on the device together).
    fn device_models(
        &mut self,
        variant: Variant,
        cancel: &CancellationToken,
    ) -> std::result::Result<(), Stop> {
        let reason = match &self.gpu {
            Some(m) if m.variant == variant => return Ok(()),
            Some(_) => "switch",
            None => "reload",
        };
        self.release();
        check(cancel)?;
        let started = Instant::now();
        let preset = variant.preset();
        let (transformer, vae) = self
            .files
            .load_models(variant, &preset, self.dtype, &self.device)
            .map_err(|e| match e {
                LoadError::Cancelled => Stop::Cancelled,
                LoadError::Device(m) if map_device_error(&m).code() == "out_of_memory" => {
                    Stop::Failed(VideoError::OutOfMemory)
                }
                _ => Stop::Failed(VideoError::Unreachable),
            })?;
        tracing::info!(
            name: "videogen.local.load",
            model = variant.model(),
            reason,
            ms = millis(started)
        );
        self.preset = preset;
        self.gpu = Some(DeviceModels {
            variant,
            transformer,
            vae,
        });
        Ok(())
    }

    fn gpu(&self) -> std::result::Result<&DeviceModels, Stop> {
        self.gpu
            .as_ref()
            .ok_or(Stop::Failed(VideoError::Unreachable))
    }

    /// Waits for the device to drain after a failed job, so freed memory is really free.
    pub(crate) fn settle(&self) {
        let _ = self.device.synchronize();
    }

    /// Makes one clip.
    pub(crate) fn generate(&mut self, job: &ClipJob) -> Result<GeneratedClip> {
        self.run(job).map_err(VideoError::from)
    }

    fn run(&mut self, job: &ClipJob) -> std::result::Result<GeneratedClip, Stop> {
        let cancel = job.cancel();
        check(cancel)?;
        // The picture first: a bad input fails before any model work.
        let picture = job
            .image
            .as_ref()
            .map(|img| prepare_image(img, job.width, job.height))
            .transpose()?;
        let phase = Instant::now();
        let encoding = self.encode(&job.prompt, &job.negative_prompt)?;
        tracing::debug!(name: "videogen.local.phase", phase = "text", ms = millis(phase));
        self.device_models(job.variant, cancel)?;
        check(cancel)?;
        let shape = LatentShape::for_video(
            self.preset.transformer.in_channels,
            job.width as usize,
            job.height as usize,
            job.frames as usize,
        );
        let condition = picture
            .map(|rgb| self.condition(&rgb, job.width as usize, job.height as usize))
            .transpose()?;
        let phase = Instant::now();
        let latents = self.denoise(
            &encoding,
            shape,
            job.seed,
            job.steps,
            condition.as_ref(),
            cancel,
        )?;
        tracing::debug!(name: "videogen.local.phase", phase = "denoise", ms = millis(phase));
        let phase = Instant::now();
        let frames = self.decode(&latents, shape, job.seed, cancel)?;
        tracing::debug!(name: "videogen.local.phase", phase = "decode", ms = millis(phase));
        check(cancel)?;
        let (w, h) = (job.width, job.height);
        let size = (w as usize) * (h as usize) * 3;
        // A loop cross-fades the end into the start before the one encode (spec 024).
        let looped;
        let kept: Vec<&[u8]> = if job.crossfade > 0 {
            let all: Vec<&[u8]> = frames.chunks_exact(size).collect();
            looped = crossfade_loop(&all, job.crossfade as usize);
            looped.iter().map(Vec::as_slice).collect()
        } else {
            frames.chunks_exact(size).collect()
        };
        let views: Vec<RgbFrame<'_>> = kept
            .iter()
            .map(|&data| RgbFrame {
                width: w,
                height: h,
                data,
            })
            .collect();
        let span = tracing::info_span!("videogen.encode", frames = views.len());
        let phase = Instant::now();
        let bytes = span.in_scope(|| encode_mp4(&views, job.fps, job.bitrate, job.max_bytes))?;
        tracing::debug!(name: "videogen.local.phase", phase = "encode", ms = millis(phase));
        let raw_frames = job
            .raw_frames
            .then(|| kept.iter().map(|&f| Bytes::copy_from_slice(f)).collect());
        Ok(GeneratedClip {
            bytes,
            content_type: "video/mp4",
            frames: u32::try_from(views.len()).unwrap_or(u32::MAX),
            fps: job.fps,
            width: w,
            height: h,
            seed: job.seed,
            raw_frames,
            tier: Some(job.tier),
            model: job.variant.model().to_owned(),
        })
    }

    /// The description's T5 encoding, from the cache when it is there. The model is distilled
    /// for no guidance, so the negative description only keys the cache.
    fn encode(&mut self, prompt: &str, negative: &str) -> std::result::Result<Encoding, Stop> {
        let key = encoding_key(prompt, negative);
        if let Some(hit) = self.encodings.as_mut().and_then(|c| c.get(&key)) {
            return Ok(hit.clone());
        }
        let started = Instant::now();
        let limit = self.preset.sampling.max_sequence_length;
        let tokens = self
            .tokenizer
            .encode(prompt, true)
            .map_err(|_| VideoError::Protocol("the description could not be tokenized".into()))?;
        let mut ids = tokens.get_ids().to_vec();
        let mut mask = tokens.get_attention_mask().to_vec();
        if ids.len() > limit {
            tracing::warn!(
                name: "videogen.local.truncated",
                tokens = ids.len(),
                limit,
                "the description is longer than the text encoder reads; the rest is ignored"
            );
        }
        // Encode only the real tokens, then pad the result to `limit` with zero rows. T5 masks
        // padded keys and its position bias depends only on distance, so the real rows are
        // what a padded encode gives; the transformer masks the padded rows. A short
        // description costs its own length, not `limit`.
        // Tokens up to the first padding position (the tokenizer may pad to a fixed length).
        let real = mask
            .iter()
            .take(limit)
            .take_while(|&&m| m == 1)
            .count()
            .max(1);
        ids.truncate(real);
        mask.truncate(real);
        let encoded = self
            .t5
            .forward(&Tensor::from_vec(ids, (1, real), &Device::Cpu)?, None)?;
        let text = if real < limit {
            let pad = Tensor::zeros(
                (1, limit - real, self.t5.d_model()),
                encoded.dtype(),
                &Device::Cpu,
            )?;
            Tensor::cat(&[&encoded, &pad], 1)?
        } else {
            encoded
        };
        mask.resize(limit, 0);
        let mask = Tensor::from_vec(mask, (1, limit), &Device::Cpu)?;
        tracing::debug!(name: "videogen.local.t5", ms = millis(started));
        let encoding = Encoding { text, mask };
        if let Some(cache) = self.encodings.as_mut() {
            cache.put(key, encoding.clone());
        }
        Ok(encoding)
    }

    /// The picture as latent frame 0, normalised and packed: `[1, tokens_per_frame, C]`.
    fn condition(
        &self,
        rgb: &[u8],
        width: usize,
        height: usize,
    ) -> std::result::Result<Tensor, Stop> {
        let pixels = Tensor::from_slice(rgb, (height, width, 3), &self.device)?
            .permute((2, 0, 1))?
            .to_dtype(DType::F32)?
            .affine(2.0 / 255.0, -1.0)?
            .reshape((1, 3, 1, height, width))?
            .to_dtype(self.dtype)?;
        let z = {
            let vae = &self.gpu()?.vae;
            vae.normalize(&vae.encode(&pixels)?)?
        };
        Ok(pack_latents(&z)?.to_dtype(DType::F32)?)
    }

    /// The distilled schedule from seeded noise; returns packed f32 latents `[1, N, C]`.
    #[allow(clippy::many_single_char_names)] // tensor axes (c, f, h, w, n) as in the model code
    fn denoise(
        &self,
        encoding: &Encoding,
        shape: LatentShape,
        seed: u64,
        steps: u32,
        condition: Option<&Tensor>,
        cancel: &CancellationToken,
    ) -> std::result::Result<Tensor, Stop> {
        let (f, h, w) = shape.grid();
        let c = shape.channels;
        let n = shape.tokens();
        let start = noise(seed, (1, c, f, h * w), &self.device)?.reshape((1, c, f, h, w))?;
        let mut x = pack_latents(&start)?;
        let text = encoding
            .text
            .to_device(&self.device)?
            .to_dtype(self.dtype)?;
        let mask = encoding.mask.to_device(&self.device)?;
        let coords = video_coords(1, shape.grid(), MODEL_FPS, &self.device)?;
        let mut sampling = self.preset.sampling.clone();
        sampling.sigmas = resample(&sampling.sigmas, steps);
        let sched = Scheduler::new(&sampling);
        let steps = sched.len();
        let timesteps = sched.timesteps();
        let sigmas = sched.sigmas().to_vec();
        let cond_tokens = shape.tokens_per_frame();
        // Conditioned tokens: timestep 0, the rest the step's timestep.
        let token_mask = condition
            .map(|_| -> candle_core::Result<Tensor> {
                let ones = Tensor::ones((1, cond_tokens), DType::F32, &self.device)?;
                let zeros = Tensor::zeros((1, n - cond_tokens), DType::F32, &self.device)?;
                Tensor::cat(&[&ones, &zeros], 1)
            })
            .transpose()?;
        for (i, &t) in timesteps.iter().enumerate() {
            check(cancel)?;
            let started = Instant::now();
            let timestep = match (&token_mask, condition) {
                (Some(m), Some(cond)) => {
                    // The reference re-noises the clean picture lightly: cond + s·noise·σ².
                    let scale = f64::from(self.preset.sampling.image_cond_noise_scale)
                        * f64::from(sigmas[i]).powi(2);
                    let jitter = noise(
                        seed.wrapping_add(1 + i as u64),
                        (1, 1, cond_tokens, c),
                        &self.device,
                    )?
                    .reshape((1, cond_tokens, c))?;
                    let noised = (cond + (jitter * scale)?)?;
                    x = Tensor::cat(&[&noised, &x.i((.., cond_tokens.., ..))?], 1)?;
                    (m.affine(-1.0, 1.0)? * f64::from(t))?
                }
                _ => Tensor::full(t, 1, &self.device)?,
            };
            let velocity =
                self.gpu()?
                    .transformer
                    .forward(&x, &text, Some(&mask), &timestep, &coords)?;
            x = sched.step(i, &velocity, &x)?;
            if let Some(cond) = condition {
                x = Tensor::cat(&[cond, &x.i((.., cond_tokens.., ..))?], 1)?;
            }
            tracing::debug!(name: "videogen.step", step = i + 1, steps, ms = millis(started));
        }
        Ok(x)
    }

    /// Denormalises, adds the preset's decode noise, decodes (tiled where needed) and
    /// returns RGB8 frames back to back.
    #[allow(clippy::many_single_char_names)] // tensor axes (c, f, h, w) as in the model code
    fn decode(
        &self,
        latents: &Tensor,
        shape: LatentShape,
        seed: u64,
        cancel: &CancellationToken,
    ) -> std::result::Result<Vec<u8>, Stop> {
        let (f, h, w) = shape.grid();
        let c = shape.channels;
        let vae = &self.gpu()?.vae;
        let z = vae.denormalize(&unpack_latents(latents, shape)?.to_dtype(self.dtype)?)?;
        let s = f64::from(self.preset.sampling.decode_noise_scale);
        let extra = noise(seed.wrapping_add(0x5eed), (1, c, f, h * w), &self.device)?
            .reshape((1, c, f, h, w))?
            .to_dtype(self.dtype)?;
        let z = ((z * (1.0 - s))? + (extra * s)?)?;
        let temb = Tensor::full(self.preset.sampling.decode_timestep, 1, &self.device)?
            .to_dtype(self.dtype)?;
        let plan = self.gpu()?.variant.tiling().plan(f, h, w);
        let mut on_piece = |i: usize, total: usize| {
            tracing::debug!(name: "videogen.decode.piece", piece = i + 1, pieces = total);
            if cancel.is_cancelled() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let video = vae
            .decode_tiled(&z, &temb, &plan, &mut on_piece)?
            .ok_or(Stop::Cancelled)?;
        // [1, 3, T, H, W] in about [−1, 1] → [T, H, W, 3] bytes.
        let frames = video
            .squeeze(0)?
            .permute((1, 2, 3, 0))?
            .affine(127.5, 127.5)?
            .clamp(0.0, 255.0)?
            .round()?
            .to_dtype(DType::U8)?
            .flatten_all()?
            .to_vec1::<u8>()?;
        Ok(frames)
    }
}

/// `steps` sigmas along the preset's curve: the preset itself for its own count, otherwise
/// evenly spaced points on its piecewise-linear interpolation.
fn resample(sigmas: &[f32], steps: u32) -> Vec<f32> {
    let steps = steps.max(1) as usize;
    if steps == sigmas.len() || sigmas.len() < 2 {
        return sigmas.to_vec();
    }
    #[allow(clippy::cast_precision_loss)] // step counts are tiny
    let last = (sigmas.len() - 1) as f32;
    (0..steps)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let pos = if steps == 1 {
                0.0
            } else {
                i as f32 * last / (steps - 1) as f32
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // pos ∈ [0, last]
            let lo = pos.floor() as usize;
            let hi = (lo + 1).min(sigmas.len() - 1);
            let frac = pos - pos.floor();
            (sigmas[hi] - sigmas[lo]).mul_add(frac, sigmas[lo])
        })
        .collect()
}

/// One clip's work, built from a validated request.
pub(crate) struct ClipJob {
    pub(crate) prompt: String,
    pub(crate) negative_prompt: String,
    pub(crate) image: Option<Bytes>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Frames to make (a count the model makes).
    pub(crate) frames: u32,
    /// Frames to cross-fade away for a loop; 0 for none.
    pub(crate) crossfade: u32,
    pub(crate) fps: u32,
    pub(crate) seed: u64,
    pub(crate) bitrate: u32,
    pub(crate) max_bytes: u64,
    pub(crate) raw_frames: bool,
    /// The tier asked for (or the generator's default) and the model and steps it maps to.
    pub(crate) tier: VideoTier,
    pub(crate) variant: Variant,
    pub(crate) steps: u32,
    cancel: CancellationToken,
}

impl ClipJob {
    /// The job for `req`, making `frames` and cross-fading `crossfade` of them away (from
    /// the settings' check) at `tier` with `steps`, with a random seed when it has none.
    pub(crate) fn new(
        req: &VideoRequest,
        (frames, crossfade): (u32, u32),
        bitrate: u32,
        tier: VideoTier,
        steps: u32,
    ) -> Self {
        Self {
            prompt: req.prompt.clone(),
            negative_prompt: req.negative_prompt.clone(),
            image: req.image.clone(),
            width: req.width,
            height: req.height,
            frames,
            crossfade,
            fps: req.fps,
            seed: req.seed.unwrap_or_else(random_seed),
            bitrate,
            max_bytes: req.max_bytes,
            raw_frames: req.raw_frames,
            tier,
            variant: Variant::for_tier(tier),
            steps,
            cancel: CancellationToken::new(),
        }
    }

    /// The job, stopped by `cancel`.
    pub(crate) fn with_cancel(mut self, cancel: CancellationToken) -> Self {
        self.cancel = cancel;
        self
    }

    /// The job's cancellation token.
    pub(crate) const fn cancel(&self) -> &CancellationToken {
        &self.cancel
    }
}

/// A seed when none was asked for: 32 bits from the standard library's per-process random
/// hasher keys and the clock (no extra dependency; not for cryptography).
fn random_seed() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    RandomState::new().hash_one(nanos) & u64::from(u32::MAX)
}

/// The encoding cache key: SHA-256 over the description and the negative description, each
/// length-prefixed so no two pairs collide by concatenation.
pub(crate) fn encoding_key(prompt: &str, negative_prompt: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    for text in [prompt, negative_prompt] {
        hash.update((text.len() as u64).to_le_bytes());
        hash.update(text.as_bytes());
    }
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_keys_separate_the_two_texts() {
        assert_ne!(encoding_key("ab", "c"), encoding_key("a", "bc"));
        assert_eq!(encoding_key("fox", ""), encoding_key("fox", ""));
    }

    #[test]
    fn resampling_keeps_the_preset_and_its_ends() {
        let preset = [1.0, 0.9937, 0.9875, 0.9812, 0.975, 0.9094, 0.725];
        assert_eq!(resample(&preset, 7), preset.to_vec());
        let four = resample(&preset, 4);
        assert_eq!(four.len(), 4);
        assert!((four[0] - 1.0).abs() < 1e-6 && (four[3] - 0.725).abs() < 1e-6);
        assert!(four.windows(2).all(|p| p[0] > p[1]));
    }

    #[test]
    fn a_request_without_a_seed_gets_a_32_bit_one() {
        let req = VideoRequest::new("x", 512, 512, 9, 1);
        let job = ClipJob::new(&req, (9, 0), 0, VideoTier::Draft, 7);
        assert!(u32::try_from(job.seed).is_ok());
        let job = ClipJob::new(&req.with_seed(9), (9, 0), 0, VideoTier::Final, 4);
        assert_eq!(job.seed, 9);
        assert_eq!((job.variant, job.steps), (Variant::Ltx13b, 4));
    }
}
