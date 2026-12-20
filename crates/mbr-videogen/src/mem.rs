//! `MemVideoGenerator`: one fixed MP4, no GPU, for tests and local development.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;

use crate::{
    CancellationToken, GeneratedClip, Result, VideoError, VideoGenerator, VideoGeneratorInfo,
    VideoRequest, VideoTier, traced, traced_health,
};

/// A generator that returns [`MemVideoGenerator::MP4`] for every successful request.
///
/// The clip is a real H.264 MP4 (9 frames, 64 × 64, 24 fps) made once by this crate's
/// encoder, so consumers can store, serve and play it. The reported `frames`, `width`,
/// `height` and `fps` echo the request, so job flows see the shape they asked for. A
/// duration or a loop is honoured as a real generator would: `frames` is what the request
/// keeps after its cross-fade ([`ClipPlan::keep`](crate::ClipPlan)).
///
/// Switches make it slow ([`delay`](Self::delay)), fail with a chosen error
/// ([`fail_with`](Self::fail_with)) or be unreachable ([`unhealthy`](Self::unhealthy)). It
/// honours cancellation like a real generator. [`max_frames`](Self::max_frames) refuses longer
/// clips with [`VideoError::TooLong`]. Clones share the call counter and the
/// [`requests`](Self::requests) log.
///
/// Tiers ([`tier`](Self::tier)) behave as in the local generator: a request's own tier wins
/// over the default, clips report the tier that made them (and the model `mem`), and
/// [`tier_max_frames`](Self::tier_max_frames) limits one tier only.
#[derive(Clone)]
pub struct MemVideoGenerator {
    delay: Option<Duration>,
    failure: Option<fn() -> VideoError>,
    unhealthy: bool,
    max_frames: Option<u32>,
    tier: Option<VideoTier>,
    tier_max_frames: HashMap<VideoTier, u32>,
    calls: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<VideoRequest>>>,
}

impl std::fmt::Debug for MemVideoGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemVideoGenerator")
            .field("delay", &self.delay)
            .field("fails", &self.failure.map(|e| e().code()))
            .field("unhealthy", &self.unhealthy)
            .field("max_frames", &self.max_frames)
            .field("tier", &self.tier)
            .field("tier_max_frames", &self.tier_max_frames)
            .field("calls", &self.calls())
            .field("requests", &self.requests().len())
            .finish()
    }
}

impl Default for MemVideoGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl MemVideoGenerator {
    /// The clip returned for every successful request.
    pub const MP4: &'static [u8] = include_bytes!("fixtures/mem-9f-64.mp4");

    /// The seed reported when the request has none.
    pub const DEFAULT_SEED: u64 = 0;

    /// A generator that answers at once.
    #[must_use]
    pub fn new() -> Self {
        Self {
            delay: None,
            failure: None,
            unhealthy: false,
            max_frames: None,
            tier: None,
            tier_max_frames: HashMap::new(),
            calls: Arc::new(AtomicUsize::new(0)),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Takes `delay` to make each clip. `Duration::MAX` never finishes.
    #[must_use]
    pub const fn delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// Fails every run with the error `error` makes, after the delay.
    #[must_use]
    pub fn fail_with(mut self, error: fn() -> VideoError) -> Self {
        self.failure = Some(error);
        self
    }

    /// Fails health checks with [`VideoError::Unreachable`]; runs still work.
    #[must_use]
    pub const fn unhealthy(mut self) -> Self {
        self.unhealthy = true;
        self
    }

    /// Refuses requests that need more than `max_frames` frames (cross-fade included) with
    /// [`VideoError::TooLong`], before any work, as the local generator does.
    #[must_use]
    pub const fn max_frames(mut self, max_frames: u32) -> Self {
        self.max_frames = Some(max_frames);
        self
    }

    /// The tier for requests that do not set one; `describe()` reports it. Without it the
    /// generator has no tiers until a request asks for one.
    #[must_use]
    pub const fn tier(mut self, tier: VideoTier) -> Self {
        self.tier = Some(tier);
        self
    }

    /// Refuses requests rendered at `tier` that need more than `frames` frames, with
    /// [`VideoError::TooLong`], as the local generator caps its larger model.
    #[must_use]
    pub fn tier_max_frames(mut self, tier: VideoTier, frames: u32) -> Self {
        self.tier_max_frames.insert(tier, frames);
        self
    }

    /// Every request that started a run, oldest first, across clones: what reached the
    /// port, for tests of code that builds requests.
    #[must_use]
    pub fn requests(&self) -> Vec<VideoRequest> {
        self.requests
            .lock()
            .map_or_else(|poisoned| poisoned.into_inner().clone(), |log| log.clone())
    }

    /// How many runs have started, across clones.
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    async fn run(&self, req: VideoRequest, cancel: CancellationToken) -> Result<GeneratedClip> {
        req.validate()?;
        let plan = req.plan()?;
        let tier = req.tier.or(self.tier);
        let tier_cap = tier.and_then(|t| self.tier_max_frames.get(&t).copied());
        let cap = match (self.max_frames, tier_cap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(max_frames) = cap
            && plan.make_at_least > max_frames
        {
            return Err(VideoError::TooLong { max_frames });
        }
        if cancel.is_cancelled() {
            return Err(VideoError::Cancelled);
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut log) = self.requests.lock() {
            log.push(req.clone());
        }
        let frames = plan.result_frames(plan.make_at_least);
        if let Some(delay) = self.delay {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(VideoError::Cancelled),
                () = sleep(delay) => {}
            }
        }
        if let Some(error) = self.failure {
            return Err(error());
        }
        if Self::MP4.len() as u64 > req.max_bytes {
            return Err(VideoError::BadOutput(
                "the clip is larger than the byte cap".into(),
            ));
        }
        let raw_frames = req.raw_frames.then(|| {
            let frame = Bytes::from(vec![0; (req.width as usize) * (req.height as usize) * 3]);
            vec![frame; frames as usize]
        });
        Ok(GeneratedClip {
            bytes: Bytes::from_static(Self::MP4),
            content_type: "video/mp4",
            frames,
            fps: req.fps,
            width: req.width,
            height: req.height,
            seed: req.seed.unwrap_or(Self::DEFAULT_SEED),
            raw_frames,
            tier,
            model: "mem".to_owned(),
        })
    }
}

/// `tokio::time::sleep`, except that a delay too long for the clock never wakes.
async fn sleep(delay: Duration) {
    match tokio::time::Instant::now().checked_add(delay) {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

impl VideoGenerator for MemVideoGenerator {
    fn describe(&self) -> VideoGeneratorInfo {
        VideoGeneratorInfo {
            adapter: "mem",
            model: "in-memory".to_owned(),
            licence: String::new(),
            fingerprint: String::new(),
            tier: self.tier,
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        let result = if self.unhealthy {
            Err(VideoError::Unreachable)
        } else {
            Ok(())
        };
        traced_health("mem", std::future::ready(result))
    }

    async fn generate(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> Result<GeneratedClip> {
        let span_req = req.clone();
        traced("mem", &span_req, self.run(req, cancel)).await
    }
}
