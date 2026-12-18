//! `LocalGenerator`: the port over a worker thread that owns the device and the models.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use bytes::Bytes;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::errors::LoadError;
use super::pipeline::{ModelFiles, Models, Stop, check, encode_png};
use super::settings::{LocalSettings, TextEncoderMode, validate_size};
use crate::{
    GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo, ImageGenerator, Result,
};

/// The adapter name in [`GeneratorInfo`] and in traces.
pub const ADAPTER: &str = "local-zimage";
/// The model label in [`GeneratorInfo`].
pub const MODEL_LABEL: &str = "z-image-turbo";

/// One picture's work, sent to the worker.
pub(crate) struct GenerateJob {
    pub(crate) prompt: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) seed: u64,
    pub(crate) max_bytes: u64,
    pub(crate) cancel: CancellationToken,
    pub(crate) reply: oneshot::Sender<Result<Vec<u8>>>,
}

/// Work for the worker thread. Each job carries the busy guard, so the generator stays busy
/// until the worker has finished with it, even if the caller stopped waiting.
pub(crate) enum Job {
    Generate(GenerateJob, BusyGuard),
    #[cfg(feature = "upscale")]
    Upscale(crate::upscale::UpscaleJob, BusyGuard),
}

/// Holds the generator's busy flag; clears it when dropped.
pub(crate) struct BusyGuard(Arc<AtomicBool>);

impl BusyGuard {
    fn take(flag: &Arc<AtomicBool>) -> Option<Self> {
        (!flag.swap(true, Ordering::AcqRel)).then(|| Self(Arc::clone(flag)))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Sets the failed flag when the worker thread ends for any reason, panics included.
struct ExitFlag(Arc<AtomicBool>);

impl Drop for ExitFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(crate) struct Inner {
    jobs: mpsc::Sender<Job>,
    busy: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    fingerprint: String,
    max_size: u32,
    steps: u32,
}

impl Inner {
    /// Denoising steps in the schedule.
    #[cfg_attr(not(feature = "upscale"), allow(dead_code))]
    pub(crate) const fn steps(&self) -> u32 {
        self.steps
    }

    /// Takes the busy flag and queues a job built around the reply channel.
    pub(crate) async fn submit<T>(
        &self,
        cancel: &CancellationToken,
        job: impl FnOnce(CancellationToken, oneshot::Sender<Result<T>>, BusyGuard) -> Job,
    ) -> Result<T> {
        if self.failed.load(Ordering::Acquire) {
            return Err(GenerateError::Unreachable);
        }
        if cancel.is_cancelled() {
            return Err(GenerateError::Cancelled);
        }
        let busy = BusyGuard::take(&self.busy).ok_or(GenerateError::Busy)?;
        // Cancelled when the caller's token is, or when this future is dropped.
        let job_cancel = cancel.child_token();
        let _abandon = job_cancel.clone().drop_guard();
        let watch = job_cancel.clone();
        let (tx, rx) = oneshot::channel();
        self.jobs
            .send(job(job_cancel, tx, busy))
            .map_err(|_| GenerateError::Unreachable)?;
        // A cancelled caller gets its answer at once; the worker stops at its next step or
        // tile and only then releases the busy flag, so the GPU never runs two jobs.
        tokio::select! {
            biased;
            reply = rx => reply.map_err(|_| {
                self.failed.store(true, Ordering::Release);
                GenerateError::Unreachable
            })?,
            () = watch.cancelled() => Err(GenerateError::Cancelled),
        }
    }
}

/// In-process Z-Image-Turbo on a local GPU, behind the [`ImageGenerator`] port.
///
/// One worker thread owns the device and the models, which stay loaded until the last clone
/// is dropped. One job runs at a time: a second call while one is running returns
/// [`GenerateError::Busy`] at once. Cancelling the token, or dropping the future, returns
/// [`GenerateError::Cancelled`] at once and stops the run before its next denoising step or
/// decode tile (up to about a second at 1024 px); the generator is busy until then.
///
/// Guidance is off (the model is distilled for it), so `negative_prompt` is ignored.
#[derive(Clone)]
pub struct LocalGenerator {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for LocalGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalGenerator")
            .field("max_size", &self.inner.max_size)
            .field("busy", &self.inner.busy.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl LocalGenerator {
    /// Settings for a generator over the Z-Image-Turbo files in `model_dir` (the diffusers
    /// layout: `transformer/`, `vae/`, `text_encoder/`, `tokenizer/`).
    pub fn builder(model_dir: impl Into<PathBuf>) -> LocalGeneratorBuilder {
        LocalGeneratorBuilder(LocalSettings::new(model_dir.into()))
    }
}

/// Settings for [`LocalGenerator`]; [`build`](Self::build) loads the models.
#[derive(Debug, Clone)]
#[must_use]
pub struct LocalGeneratorBuilder(LocalSettings);

impl LocalGeneratorBuilder {
    /// Denoising steps per picture (default 9; 6 is a faster, slightly softer preset).
    pub const fn steps(mut self, steps: u32) -> Self {
        self.0.steps = if steps == 0 { 1 } else { steps };
        self
    }

    /// The largest side accepted, in pixels (default 1280).
    pub const fn max_size(mut self, px: u32) -> Self {
        self.0.max_size = px;
        self
    }

    /// Where the text encoder lives between requests (default [`TextEncoderMode::PerRequest`]).
    pub const fn text_encoder(mut self, mode: TextEncoderMode) -> Self {
        self.0.text_encoder = mode;
        self
    }

    /// How many descriptions' encodings to keep (default 32; 0 keeps none).
    pub const fn encoding_cache(mut self, entries: usize) -> Self {
        self.0.encoding_cache = entries;
        self
    }

    /// The CUDA device ordinal (default 0).
    pub const fn device(mut self, ordinal: usize) -> Self {
        self.0.device = ordinal;
        self
    }

    /// Finds the files, starts the worker thread and loads the models on it.
    ///
    /// # Errors
    /// [`LoadError::Cancelled`] if `cancel` is cancelled before or during loading;
    /// [`LoadError::MissingFile`] naming the absent part; [`LoadError::BadWeights`] or
    /// [`LoadError::Device`] when the files or the GPU cannot be used.
    pub async fn build(
        self,
        cancel: CancellationToken,
    ) -> std::result::Result<LocalGenerator, LoadError> {
        if cancel.is_cancelled() {
            return Err(LoadError::Cancelled);
        }
        let settings = self.0;
        let files = ModelFiles::locate(&settings.model_dir)?;
        let max_size = settings.max_size;
        let steps = settings.steps;
        let (jobs, rx) = mpsc::channel::<Job>();
        let (loaded_tx, loaded) = oneshot::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let exit = ExitFlag(Arc::clone(&failed));
        std::thread::Builder::new()
            .name("imagegen-local".to_owned())
            .spawn(move || {
                let _exit = exit;
                let span = tracing::info_span!(
                    "imagegen.local.load",
                    device = settings.device,
                    text_encoder_mode = ?settings.text_encoder,
                    load_ms = tracing::field::Empty,
                );
                let started = Instant::now();
                let models = span.in_scope(|| Models::load(settings, files, &cancel));
                span.record(
                    "load_ms",
                    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                );
                match models {
                    Ok(models) => {
                        if loaded_tx.send(Ok(models.fingerprint.clone())).is_ok() {
                            work(models, &rx);
                        }
                    }
                    Err(e) => {
                        let _ = loaded_tx.send(Err(e));
                    }
                }
            })
            .map_err(|_| LoadError::Device("the worker thread could not start".to_owned()))?;
        let fingerprint = loaded
            .await
            .map_err(|_| LoadError::Device("the worker stopped while loading".to_owned()))??;
        Ok(LocalGenerator {
            inner: Arc::new(Inner {
                jobs,
                busy: Arc::new(AtomicBool::new(false)),
                failed,
                fingerprint,
                max_size,
                steps,
            }),
        })
    }
}

/// The worker loop: one job at a time until every sender is gone.
fn work(mut models: Models, rx: &mpsc::Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Generate(job, _busy) => {
                let result = generate(&mut models, &job);
                settle(&models, result.as_ref().err());
                let _ = job.reply.send(result);
            }
            #[cfg(feature = "upscale")]
            Job::Upscale(job, _busy) => {
                let result = crate::upscale::run(&mut models, &job);
                settle(&models, result.as_ref().err());
                let _ = job.reply.send(result);
            }
        }
        // `_busy` drops here, after the reply, so the next caller finds the worker free.
    }
}

/// After a failed job, waits for the device to drain so freed memory is really free.
fn settle(models: &Models, error: Option<&GenerateError>) {
    if error.is_some() {
        let _ = models.device.synchronize();
    }
}

fn generate(models: &mut Models, job: &GenerateJob) -> Result<Vec<u8>> {
    let mut run = || -> std::result::Result<Vec<u8>, Stop> {
        check(&job.cancel)?;
        let cap = models.encode(&job.prompt)?;
        let latents = models.denoise(&cap, job.width, job.height, job.seed, &job.cancel)?;
        drop(cap);
        let rgb = models.decode(&latents, &job.cancel)?;
        check(&job.cancel)?;
        encode_png(rgb, job.width, job.height, job.max_bytes).map_err(Stop::Failed)
    };
    run().map_err(GenerateError::from)
}

impl ImageGenerator for LocalGenerator {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: ADAPTER,
            model_label: MODEL_LABEL.to_owned(),
            workflow_fingerprint: Some(format!("sha256:{}", self.inner.fingerprint)),
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        let failed = self.inner.failed.load(Ordering::Acquire);
        crate::traced_health(ADAPTER, async move {
            if failed {
                Err(GenerateError::Unreachable)
            } else {
                Ok(())
            }
        })
    }

    fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedImage>> + Send {
        let inner = Arc::clone(&self.inner);
        async move {
            crate::traced(ADAPTER, &req, async {
                req.validate()?;
                validate_size(req.width, req.height, inner.max_size)?;
                let seed = req.seed.unwrap_or_else(crate::random_seed);
                let png = inner
                    .submit(&cancel, |cancel, reply, busy| {
                        Job::Generate(
                            GenerateJob {
                                prompt: req.prompt.clone(),
                                width: req.width,
                                height: req.height,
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
            })
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_guard_is_exclusive_and_clears_on_drop() {
        let flag = Arc::new(AtomicBool::new(false));
        let first = BusyGuard::take(&flag).expect("free");
        assert!(
            BusyGuard::take(&flag).is_none(),
            "second taker must see busy"
        );
        drop(first);
        assert!(BusyGuard::take(&flag).is_some());
    }

    #[tokio::test]
    async fn build_checks_cancel_and_files_before_any_device_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = LocalGenerator::builder(dir.path())
            .build(cancel)
            .await
            .expect_err("cancelled");
        assert_eq!(err, LoadError::Cancelled);
        let err = LocalGenerator::builder(dir.path())
            .build(CancellationToken::new())
            .await
            .expect_err("missing");
        assert_eq!(err, LoadError::MissingFile("transformer weights"));
    }
}
