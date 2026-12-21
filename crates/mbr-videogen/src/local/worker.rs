//! `LocalVideoGenerator`: the port over a worker thread that owns the device and the models,
//! as `mbr-imagegen`'s `LocalGenerator` does.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use mbr_imagegen::LoadError;
use mbr_imagegen::local::parts::{GpuGuard, GpuLock, GpuMember, map_device_error};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::pipeline::{ClipJob, ModelFiles, Models};
use super::settings::LocalSettings;
use super::variant::{MODEL_2B, Variant, steps_for};
use crate::{
    GeneratedClip, Result, VideoError, VideoGenerator, VideoGeneratorInfo, VideoRequest, VideoTier,
    traced, traced_health,
};

/// The adapter name in [`VideoGeneratorInfo`] and in traces.
pub const ADAPTER: &str = "local-ltx";
/// The 2B model's name; use [`MODEL_2B`](super::MODEL_2B), or `describe().model`, which
/// follows the generator's tier.
#[deprecated(
    since = "0.4.0",
    note = "use MODEL_2B or MODEL_13B; describe() names the tier's model"
)]
pub const MODEL: &str = MODEL_2B;
/// The model's licence in [`VideoGeneratorInfo`].
pub const LICENCE: &str = "LTXV Open Weights License 0.X";

/// Work for the worker thread. A clip job carries its [`Hold`], so the generator stays busy
/// (and keeps the GPU lock) until the worker has finished with it, even if the caller stopped
/// waiting.
enum Job {
    Generate(ClipJob, oneshot::Sender<Result<GeneratedClip>>, Hold),
    /// Drop the models; the reply fires once they are gone.
    Release(oneshot::Sender<()>),
}

/// What a running job holds: the generator's busy flag and, with a [`GpuLock`], the lock.
struct Hold {
    _busy: BusyGuard,
    _gpu: Option<GpuGuard>,
}

/// Holds the generator's busy flag; clears it when dropped.
struct BusyGuard(Arc<AtomicBool>);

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

struct Inner {
    jobs: mpsc::Sender<Job>,
    busy: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    fingerprint: String,
    settings: LocalSettings,
    /// Which models' files exist (paths only; checked before a request reaches the worker).
    files: ModelFiles,
    gpu: Option<GpuMember>,
}

impl Inner {
    /// Takes the busy flag, then the GPU lock if there is one, queues the job and waits for
    /// its clip, or for `cancel`.
    async fn submit(&self, job: ClipJob, cancel: &CancellationToken) -> Result<GeneratedClip> {
        if self.failed.load(Ordering::Acquire) {
            return Err(VideoError::Unreachable);
        }
        if cancel.is_cancelled() {
            return Err(VideoError::Cancelled);
        }
        // Own busy flag first: a second call to a running generator is busy at once rather
        // than queueing on the GPU lock.
        let busy = BusyGuard::take(&self.busy).ok_or(VideoError::Busy)?;
        let hold = Hold {
            _gpu: match &self.gpu {
                None => None,
                Some(member) => tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Err(VideoError::Cancelled),
                    guard = member.acquire() => Some(guard.map_err(|_| VideoError::Busy)?),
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
            .send(Job::Generate(job.with_cancel(job_cancel), tx, hold))
            .map_err(|_| VideoError::Unreachable)?;
        // A cancelled caller gets its answer at once; the worker stops at its next step or
        // tile and only then frees the busy flag and the lock, so the GPU never runs two jobs.
        tokio::select! {
            biased;
            reply = rx => reply.map_err(|_| {
                self.failed.store(true, Ordering::Release);
                VideoError::Unreachable
            })?,
            () = watch.cancelled() => Err(VideoError::Cancelled),
        }
    }
}

/// In-process LTX-Video 0.9.8 distilled on a local GPU, behind the [`VideoGenerator`] port:
/// the 2B for [`VideoTier::Draft`], the 13B for [`VideoTier::Preview`] and
/// [`VideoTier::Final`] (see [`tier`](LocalVideoGeneratorBuilder::tier)).
///
/// One worker thread owns the device and the models, which stay loaded until the last clone
/// is dropped or [`release`](Self::release) is called. A request for a tier served by the
/// other model swaps the models on the device inside that request (10–17 s); the text
/// encoder is shared and stays loaded. One clip at a time: a second call
/// while one is running returns [`VideoError::Busy`] at once. Cancelling the token, or
/// dropping the future, returns [`VideoError::Cancelled`] at once and stops the run before
/// its next denoising step or decode tile; the generator is busy until then.
#[derive(Clone)]
pub struct LocalVideoGenerator {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for LocalVideoGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalVideoGenerator")
            .field("max_pixels", &self.inner.settings.max_pixels)
            .field("max_frames", &self.inner.settings.max_frames)
            .field("busy", &self.inner.busy.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl LocalVideoGenerator {
    /// Settings for a generator over the LTX-Video files in `model_dir`:
    /// `ltxv-2b-0.9.8-distilled.safetensors` (draft tier) and/or
    /// `ltxv-13b-0.9.8-distilled-fp8.safetensors` (preview and final tiers), plus
    /// `text_encoder_gguf/t5-v1_1-xxl-encoder-Q5_K_M.gguf` and
    /// `text_encoder_gguf/tokenizer.json`. Only the default tier's model must be present.
    pub fn builder(model_dir: impl Into<PathBuf>) -> LocalVideoGeneratorBuilder {
        LocalVideoGeneratorBuilder {
            settings: LocalSettings::new(model_dir.into()),
            gpu_lock: None,
            #[cfg(feature = "models")]
            held: Vec::new(),
        }
    }

    /// Drops the loaded models to free GPU memory. The next request loads them again before
    /// it runs. Waits for a running clip to finish first.
    ///
    /// # Errors
    /// [`VideoError::Unreachable`] when the worker has stopped.
    pub async fn release(&self) -> Result<()> {
        if self.inner.failed.load(Ordering::Acquire) {
            return Err(VideoError::Unreachable);
        }
        let (tx, rx) = oneshot::channel();
        self.inner
            .jobs
            .send(Job::Release(tx))
            .map_err(|_| VideoError::Unreachable)?;
        rx.await.map_err(|_| VideoError::Unreachable)?;
        if let Some(member) = &self.inner.gpu {
            member.released();
        }
        Ok(())
    }
}

/// Settings for [`LocalVideoGenerator`]; [`build`](Self::build) loads the models.
#[derive(Debug, Clone)]
#[must_use]
pub struct LocalVideoGeneratorBuilder {
    settings: LocalSettings,
    gpu_lock: Option<GpuLock>,
    /// The store entries the files come from, held in use for the generator's life.
    #[cfg(feature = "models")]
    held: Vec<mbr_models::Installed>,
}

impl LocalVideoGeneratorBuilder {
    /// The folder the models are loaded from.
    #[must_use]
    pub fn model_dir(&self) -> &std::path::Path {
        &self.settings.model_dir
    }

    #[cfg(feature = "models")]
    pub(crate) fn hold(mut self, installed: Vec<mbr_models::Installed>) -> Self {
        self.held = installed;
        self
    }

    /// The tier for requests that do not set one (default [`VideoTier::Draft`], the 2B).
    /// `build` loads, and requires, that tier's model; `describe()` names it.
    pub const fn tier(mut self, tier: VideoTier) -> Self {
        self.settings.tier = tier;
        self
    }

    /// Denoising steps per clip for the draft and final tiers (default 7, the distilled
    /// preset's timesteps); the preview tier uses at most
    /// [`PREVIEW_STEPS`](super::PREVIEW_STEPS).
    pub const fn steps(mut self, steps: u32) -> Self {
        self.settings.steps = if steps == 0 { 1 } else { steps };
        self
    }

    /// The largest clip area accepted, in pixels (default 768 × 512 = 393 216). The 13B is
    /// capped at [`MAX_PIXELS_13B`](super::MAX_PIXELS_13B) whatever this says.
    pub const fn max_pixels(mut self, pixels: u32) -> Self {
        self.settings.max_pixels = pixels;
        self
    }

    /// The longest clip accepted, in frames (default 97). Must be `8n + 1`; checked by
    /// [`build`](Self::build). The 13B is capped at
    /// [`MAX_FRAMES_13B`](super::MAX_FRAMES_13B) whatever this says.
    pub const fn max_frames(mut self, frames: u32) -> Self {
        self.settings.max_frames = frames;
        self
    }

    /// Allows clips up to [`LONG_CLIP_FRAMES`](super::LONG_CLIP_FRAMES) frames (265, about
    /// 11 s at 24 fps): the longest measured to fit a 24 GB GPU at 768 × 512, enough for a
    /// 10 s loop with a 1 s cross-fade. Keep [`max_pixels`](Self::max_pixels) at its default
    /// with it: larger clips this long run out of memory.
    pub const fn long_clips(self) -> Self {
        self.max_frames(super::settings::LONG_CLIP_FRAMES)
    }

    /// How many descriptions' text encodings to keep (default 32; 0 keeps none).
    pub const fn encoding_cache(mut self, entries: usize) -> Self {
        self.settings.encoding_cache = entries;
        self
    }

    /// The clip's bitrate in bits per second (default 0: `0.3 × w × h × 24`).
    pub const fn bitrate(mut self, bits_per_second: u32) -> Self {
        self.settings.bitrate = bits_per_second;
        self
    }

    /// The CUDA device ordinal (default 0).
    pub const fn device(mut self, ordinal: usize) -> Self {
        self.settings.device = ordinal;
        self
    }

    /// Shares the GPU with other local generators through `lock` (default: no lock). Loading
    /// and every clip take the lock; under `Residency::Exclusive` this generator's models are
    /// released when another generator takes it, and reload on the next request.
    pub fn gpu_lock(mut self, lock: GpuLock) -> Self {
        self.gpu_lock = Some(lock);
        self
    }

    /// Checks the settings, finds the files, starts the worker thread and loads the models on
    /// it.
    ///
    /// # Errors
    /// [`LoadError::Cancelled`] if `cancel` is cancelled before or during loading;
    /// [`LoadError::Invalid`] naming an unusable setting; [`LoadError::MissingFile`] naming
    /// the absent part (the default tier's model, the text encoder or the tokenizer); [`LoadError::BadWeights`] or [`LoadError::Device`] when the files or
    /// the GPU cannot be used, or when the GPU lock stays held by another generator.
    pub async fn build(
        self,
        cancel: CancellationToken,
    ) -> std::result::Result<LocalVideoGenerator, LoadError> {
        if cancel.is_cancelled() {
            return Err(LoadError::Cancelled);
        }
        let settings = self.settings;
        #[cfg(feature = "models")]
        let held = self.held;
        settings.check().map_err(LoadError::Invalid)?;
        let variant = Variant::for_tier(settings.tier);
        let files = ModelFiles::locate(&settings.model_dir, variant)?;
        let worker_files = files.clone();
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
        let worker_settings = settings.clone();
        std::thread::Builder::new()
            .name("videogen-local".to_owned())
            .spawn(move || {
                let _exit = exit;
                #[cfg(feature = "models")]
                let _held = held;
                let reload = Reload {
                    settings: worker_settings,
                    files: worker_files,
                    variant,
                };
                match reload.load(&cancel) {
                    Ok(models) => {
                        if loaded_tx.send(Ok(models.fingerprint().to_owned())).is_ok() {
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
        Ok(LocalVideoGenerator {
            inner: Arc::new(Inner {
                jobs,
                busy: Arc::new(AtomicBool::new(false)),
                failed,
                fingerprint,
                settings,
                files,
                gpu,
            }),
        })
    }
}

/// What the worker needs to load the models (again, after a release).
struct Reload {
    settings: LocalSettings,
    files: ModelFiles,
    /// The default tier's model, loaded first.
    variant: Variant,
}

impl Reload {
    fn load(&self, cancel: &CancellationToken) -> std::result::Result<Models, LoadError> {
        let span = tracing::info_span!(
            "videogen.local.load",
            device = self.settings.device,
            model = self.variant.model(),
            reason = "first",
            load_ms = tracing::field::Empty,
        );
        let started = Instant::now();
        let models =
            span.in_scope(|| Models::load(&self.settings, &self.files, self.variant, cancel));
        span.record(
            "load_ms",
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
        models
    }
}

/// A reload failure as the job's error: a cancelled load is `Cancelled`, a full GPU is
/// `OutOfMemory`, anything else leaves the generator unable to work.
fn reload_error(e: &LoadError) -> VideoError {
    match e {
        LoadError::Cancelled => VideoError::Cancelled,
        LoadError::Device(message) if map_device_error(message).code() == "out_of_memory" => {
            VideoError::OutOfMemory
        }
        _ => VideoError::Unreachable,
    }
}

/// The worker loop: one job at a time until every sender is gone. Released models load again
/// lazily, inside the next job (and so inside its GPU lock).
fn work(mut models: Option<Models>, reload: &Reload, rx: &mpsc::Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Generate(job, reply, _hold) => {
                let result = run(&mut models, reload, &job);
                let _ = reply.send(result);
            }
            Job::Release(done) => {
                // Frees the transformer and the VAE; T5 and its cache stay, so the next clip
                // reloads only the device models.
                if let Some(m) = models.as_mut() {
                    m.release();
                }
                let _ = done.send(());
            }
        }
        // `_hold` drops here, after the reply, so the next caller finds the worker free.
    }
}

/// Runs one clip, loading the models first if they were released.
fn run(models: &mut Option<Models>, reload: &Reload, job: &ClipJob) -> Result<GeneratedClip> {
    if models.is_none() {
        *models = Some(reload.load(job.cancel()).map_err(|e| reload_error(&e))?);
    }
    let m = models.as_mut().ok_or(VideoError::Unreachable)?;
    let result = m.generate(job);
    if result.is_err() {
        // After a failed job, wait for the device to drain so freed memory is really free.
        m.settle();
    }
    result
}

impl VideoGenerator for LocalVideoGenerator {
    fn describe(&self) -> VideoGeneratorInfo {
        let tier = self.inner.settings.tier;
        VideoGeneratorInfo {
            adapter: ADAPTER,
            model: Variant::for_tier(tier).model().to_owned(),
            licence: LICENCE.to_owned(),
            fingerprint: format!("sha256:{}", self.inner.fingerprint),
            tier: Some(tier),
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        let failed = self.inner.failed.load(Ordering::Acquire);
        traced_health(ADAPTER, async move {
            if failed {
                Err(VideoError::Unreachable)
            } else {
                Ok(())
            }
        })
    }

    fn generate(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedClip>> + Send {
        let inner = Arc::clone(&self.inner);
        async move {
            traced(ADAPTER, &req, async {
                req.validate()?;
                let tier = req.tier.unwrap_or(inner.settings.tier);
                let variant = Variant::for_tier(tier);
                if inner.files.weights(variant).is_none() {
                    return Err(VideoError::Refused(format!(
                        "the {} weights are not installed",
                        variant.size()
                    )));
                }
                let plan = inner.settings.validate(&req, variant)?;
                let steps = steps_for(tier, inner.settings.steps);
                let job = ClipJob::new(&req, plan, inner.settings.bitrate, tier, steps);
                inner.submit(job, &cancel).await
            })
            .await
        }
    }
}
