//! `LocalGenerator`: the port over a worker thread that owns the device and the models.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use bytes::Bytes;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::errors::{LoadError, map_device_error};
use super::parts::{GpuGuard, GpuLock, GpuMember};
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

/// Work for the worker thread. Each job carries its [`Hold`], so the generator stays busy (and
/// keeps the GPU lock) until the worker has finished with it, even if the caller stopped
/// waiting.
pub(crate) enum Job {
    Generate(GenerateJob, Hold),
    #[cfg(feature = "upscale")]
    Upscale(crate::upscale::UpscaleJob, Hold),
    /// Drop the models; the reply fires once they are gone.
    Release(oneshot::Sender<()>),
}

/// What a running job holds: the generator's busy flag and, with a [`GpuLock`], the lock.
pub(crate) struct Hold {
    _busy: BusyGuard,
    _gpu: Option<GpuGuard>,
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
    gpu: Option<GpuMember>,
}

impl Inner {
    /// Denoising steps in the schedule.
    #[cfg_attr(not(feature = "upscale"), allow(dead_code))]
    pub(crate) const fn steps(&self) -> u32 {
        self.steps
    }

    /// Takes the busy flag, then the GPU lock if there is one, and queues a job built around
    /// the reply channel.
    pub(crate) async fn submit<T>(
        &self,
        cancel: &CancellationToken,
        job: impl FnOnce(CancellationToken, oneshot::Sender<Result<T>>, Hold) -> Job,
    ) -> Result<T> {
        if self.failed.load(Ordering::Acquire) {
            return Err(GenerateError::Unreachable);
        }
        if cancel.is_cancelled() {
            return Err(GenerateError::Cancelled);
        }
        // Own busy flag first: a second call to a running generator is busy at once rather
        // than queueing on the GPU lock.
        let busy = BusyGuard::take(&self.busy).ok_or(GenerateError::Busy)?;
        let hold = Hold {
            _gpu: match &self.gpu {
                None => None,
                Some(member) => tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Err(GenerateError::Cancelled),
                    guard = member.acquire() => Some(guard?),
                },
            },
            _busy: busy,
        };
        // Cancelled when the caller's token is, or when this future is dropped.
        let job_cancel = cancel.child_token();
        let _abandon = job_cancel.clone().drop_guard();
        let watch = job_cancel.clone();
        let (tx, rx) = oneshot::channel();
        self.jobs
            .send(job(job_cancel, tx, hold))
            .map_err(|_| GenerateError::Unreachable)?;
        // A cancelled caller gets its answer at once; the worker stops at its next step or
        // tile and only then releases the busy flag and the lock, so the GPU never runs two
        // jobs.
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
        LocalGeneratorBuilder {
            settings: LocalSettings::new(model_dir.into()),
            gpu_lock: None,
            #[cfg(feature = "models")]
            held: None,
        }
    }

    /// Drops the loaded models to free GPU memory. The next request loads them again (about
    /// 10 s from bf16 weights) before it runs. Waits for a running job to finish first.
    ///
    /// # Errors
    /// [`GenerateError::Unreachable`] when the worker has stopped.
    pub async fn release(&self) -> Result<()> {
        if self.inner.failed.load(Ordering::Acquire) {
            return Err(GenerateError::Unreachable);
        }
        let (tx, rx) = oneshot::channel();
        self.inner
            .jobs
            .send(Job::Release(tx))
            .map_err(|_| GenerateError::Unreachable)?;
        rx.await.map_err(|_| GenerateError::Unreachable)?;
        if let Some(member) = &self.inner.gpu {
            member.released();
        }
        Ok(())
    }
}

/// Settings for [`LocalGenerator`]; [`build`](Self::build) loads the models.
#[derive(Debug, Clone)]
#[must_use]
pub struct LocalGeneratorBuilder {
    settings: LocalSettings,
    gpu_lock: Option<GpuLock>,
    /// The store entry the files come from, held in use for the generator's life.
    #[cfg(feature = "models")]
    held: Option<mbr_models::Installed>,
}

impl LocalGeneratorBuilder {
    /// The folder the models are loaded from.
    #[must_use]
    pub fn model_dir(&self) -> &std::path::Path {
        &self.settings.model_dir
    }

    #[cfg(feature = "models")]
    pub(crate) fn hold(mut self, installed: mbr_models::Installed) -> Self {
        self.held = Some(installed);
        self
    }

    /// Denoising steps per picture (default 9; 6 is a faster, slightly softer preset).
    pub const fn steps(mut self, steps: u32) -> Self {
        self.settings.steps = if steps == 0 { 1 } else { steps };
        self
    }

    /// The largest side accepted, in pixels (default 1280).
    pub const fn max_size(mut self, px: u32) -> Self {
        self.settings.max_size = px;
        self
    }

    /// Where the text encoder lives between requests (default [`TextEncoderMode::PerRequest`]).
    pub const fn text_encoder(mut self, mode: TextEncoderMode) -> Self {
        self.settings.text_encoder = mode;
        self
    }

    /// How many descriptions' encodings to keep (default 32; 0 keeps none).
    pub const fn encoding_cache(mut self, entries: usize) -> Self {
        self.settings.encoding_cache = entries;
        self
    }

    /// The CUDA device ordinal (default 0).
    pub const fn device(mut self, ordinal: usize) -> Self {
        self.settings.device = ordinal;
        self
    }

    /// Shares the GPU with other local generators through `lock` (default: no lock). Loading
    /// and every job take the lock; under
    /// [`Residency::Exclusive`](super::parts::Residency::Exclusive) this generator's models
    /// are released when another generator takes it, and reload on the next request.
    pub fn gpu_lock(mut self, lock: GpuLock) -> Self {
        self.gpu_lock = Some(lock);
        self
    }

    /// Finds the files, starts the worker thread and loads the models on it.
    ///
    /// # Errors
    /// [`LoadError::Cancelled`] if `cancel` is cancelled before or during loading;
    /// [`LoadError::MissingFile`] naming the absent part; [`LoadError::BadWeights`] or
    /// [`LoadError::Device`] when the files or the GPU cannot be used, or when the GPU lock
    /// stays held by another generator.
    pub async fn build(
        self,
        cancel: CancellationToken,
    ) -> std::result::Result<LocalGenerator, LoadError> {
        if cancel.is_cancelled() {
            return Err(LoadError::Cancelled);
        }
        let settings = self.settings;
        #[cfg(feature = "models")]
        let held = self.held;
        let files = ModelFiles::locate(&settings.model_dir)?;
        let max_size = settings.max_size;
        let steps = settings.steps;
        let (jobs, rx) = mpsc::channel::<Job>();
        // The member's releaser asks this generator's worker to drop its models.
        let gpu = self.gpu_lock.map(|lock| {
            let jobs = jobs.clone();
            lock.join(move || {
                let (tx, rx) = oneshot::channel();
                jobs.send(Job::Release(tx)).ok()?;
                Some(rx)
            })
        });
        // Loading counts as GPU work: under Exclusive it first releases the other resident.
        let loading = match &gpu {
            None => None,
            Some(member) => Some(member.acquire().await.map_err(|_| {
                LoadError::Device("the GPU lock is held by another generator".to_owned())
            })?),
        };
        let (loaded_tx, loaded) = oneshot::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let exit = ExitFlag(Arc::clone(&failed));
        std::thread::Builder::new()
            .name("imagegen-local".to_owned())
            .spawn(move || {
                let _exit = exit;
                #[cfg(feature = "models")]
                let _held = held;
                let reload = Reload { settings, files };
                match reload.load(true, &cancel) {
                    Ok(models) => {
                        if loaded_tx.send(Ok(models.fingerprint.clone())).is_ok() {
                            work(Some(models), &reload, &rx);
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
        drop(loading);
        Ok(LocalGenerator {
            inner: Arc::new(Inner {
                jobs,
                busy: Arc::new(AtomicBool::new(false)),
                failed,
                fingerprint,
                max_size,
                steps,
                gpu,
            }),
        })
    }
}

/// What the worker needs to load the models again after a release.
struct Reload {
    settings: LocalSettings,
    files: ModelFiles,
}

impl Reload {
    /// Loads the models; `transformer` is false when the next job's first step will load it.
    fn load(
        &self,
        transformer: bool,
        cancel: &CancellationToken,
    ) -> std::result::Result<Models, LoadError> {
        let span = tracing::info_span!(
            "imagegen.local.load",
            device = self.settings.device,
            text_encoder_mode = ?self.settings.text_encoder,
            load_ms = tracing::field::Empty,
        );
        let started = Instant::now();
        let models = span.in_scope(|| {
            Models::load(
                self.settings.clone(),
                self.files.clone(),
                transformer,
                cancel,
            )
        });
        span.record(
            "load_ms",
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
        models
    }
}

/// A reload failure as the job's error: a cancelled load is `Cancelled`, a full GPU is
/// `OutOfMemory`, anything else leaves the generator unable to work.
fn reload_error(e: &LoadError) -> GenerateError {
    match e {
        LoadError::Cancelled => GenerateError::Cancelled,
        LoadError::Device(message) => match map_device_error(message) {
            GenerateError::OutOfMemory => GenerateError::OutOfMemory,
            _ => GenerateError::Unreachable,
        },
        _ => GenerateError::Unreachable,
    }
}

/// The worker loop: one job at a time until every sender is gone. Released models load again
/// lazily, inside the next job (and so inside its GPU lock).
fn work(mut models: Option<Models>, reload: &Reload, rx: &mpsc::Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Generate(job, _hold) => {
                let result = with_models(&mut models, reload, &job.cancel, |m| generate(m, &job));
                let _ = job.reply.send(result);
            }
            #[cfg(feature = "upscale")]
            Job::Upscale(job, _hold) => {
                let result = with_models(&mut models, reload, &job.cancel, |m| {
                    crate::upscale::run(m, &job)
                });
                let _ = job.reply.send(result);
            }
            Job::Release(done) => {
                if let Some(m) = models.take() {
                    let device = m.device.clone();
                    drop(m);
                    let _ = device.synchronize();
                }
                let _ = done.send(());
            }
        }
        // `_hold` drops here, after the reply, so the next caller finds the worker free.
    }
}

/// Runs `f` on the models, loading them first if they were released.
fn with_models<T>(
    models: &mut Option<Models>,
    reload: &Reload,
    cancel: &CancellationToken,
    f: impl FnOnce(&mut Models) -> Result<T>,
) -> Result<T> {
    if models.is_none() {
        *models = Some(reload.load(false, cancel).map_err(|e| reload_error(&e))?);
    }
    let m = models.as_mut().ok_or(GenerateError::Unreachable)?;
    let result = f(m);
    settle(m, result.as_ref().err());
    result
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
        let cap = models.encode(&job.prompt, &job.cancel)?;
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
                req.refuse_references()?;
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

    /// An `Inner` with no real worker: jobs land in the returned receiver.
    fn inner_with(gpu: Option<GpuMember>) -> (Inner, mpsc::Receiver<Job>) {
        let (jobs, rx) = mpsc::channel();
        let inner = Inner {
            jobs,
            busy: Arc::new(AtomicBool::new(false)),
            failed: Arc::new(AtomicBool::new(false)),
            fingerprint: String::new(),
            max_size: 1024,
            steps: 9,
            gpu,
        };
        (inner, rx)
    }

    fn job(cancel: CancellationToken, reply: oneshot::Sender<Result<Vec<u8>>>, hold: Hold) -> Job {
        Job::Generate(
            GenerateJob {
                prompt: String::new(),
                width: 512,
                height: 512,
                seed: 1,
                max_bytes: 1,
                cancel,
                reply,
            },
            hold,
        )
    }

    #[tokio::test]
    async fn a_held_gpu_lock_makes_a_request_busy_quickly_and_queues_nothing() {
        use super::super::parts::Residency;
        let lock = GpuLock::new(Residency::Exclusive);
        let other = lock.join(|| None);
        let _held = other.acquire().await.expect("free");
        let (inner, rx) = inner_with(Some(lock.join(|| None)));
        let started = Instant::now();
        let err = inner
            .submit(&CancellationToken::new(), job)
            .await
            .expect_err("busy");
        assert_eq!(err, GenerateError::Busy);
        assert!(started.elapsed().as_millis() < 100);
        assert!(rx.try_recv().is_err(), "no job may reach the worker");
        assert!(
            BusyGuard::take(&inner.busy).is_some(),
            "the busy flag is free again"
        );
    }

    #[tokio::test]
    async fn the_gpu_lock_travels_with_the_job_until_the_worker_drops_it() {
        use super::super::parts::Residency;
        let lock = GpuLock::new(Residency::Shared);
        let (inner, rx) = inner_with(Some(lock.join(|| None)));
        let probe = lock.join(|| None);
        let worker = std::thread::spawn(move || {
            let Ok(Job::Generate(job, hold)) = rx.recv() else {
                panic!("expected a generate job");
            };
            let _ = job.reply.send(Ok(vec![1]));
            hold
        });
        let out = inner.submit(&CancellationToken::new(), job).await;
        assert_eq!(out.expect("reply"), vec![1]);
        let hold = worker.join().expect("worker");
        assert_eq!(
            probe.acquire().await.err(),
            Some(GenerateError::Busy),
            "held while the job's hold lives"
        );
        drop(hold);
        assert!(probe.acquire().await.is_ok());
    }

    #[tokio::test]
    async fn release_round_trips_through_the_worker() {
        let (inner, rx) = inner_with(None);
        let generator = LocalGenerator {
            inner: Arc::new(inner),
        };
        let worker = std::thread::spawn(move || {
            let Ok(Job::Release(done)) = rx.recv() else {
                panic!("expected a release job");
            };
            let _ = done.send(());
        });
        generator.release().await.expect("released");
        worker.join().expect("worker");
        // With the worker gone, release reports it.
        assert_eq!(generator.release().await, Err(GenerateError::Unreachable));
    }
}
