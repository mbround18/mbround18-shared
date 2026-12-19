//! `MemVideoGenerator`: one fixed MP4, no GPU, for tests and local development.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;

use crate::{
    CancellationToken, GeneratedClip, Result, VideoError, VideoGenerator, VideoGeneratorInfo,
    VideoRequest, traced, traced_health,
};

/// A generator that returns [`MemVideoGenerator::MP4`] for every successful request.
///
/// The clip is a real H.264 MP4 (9 frames, 64 × 64, 24 fps) made once by this crate's
/// encoder, so consumers can store, serve and play it. The reported `frames`, `width`,
/// `height` and `fps` echo the request, so job flows see the shape they asked for.
///
/// Switches make it slow ([`delay`](Self::delay)), fail with a chosen error
/// ([`fail_with`](Self::fail_with)) or be unreachable ([`unhealthy`](Self::unhealthy)). It
/// honours cancellation like a real generator. Clones share the call counter.
#[derive(Clone)]
pub struct MemVideoGenerator {
    delay: Option<Duration>,
    failure: Option<fn() -> VideoError>,
    unhealthy: bool,
    calls: Arc<AtomicUsize>,
}

impl std::fmt::Debug for MemVideoGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemVideoGenerator")
            .field("delay", &self.delay)
            .field("fails", &self.failure.map(|e| e().code()))
            .field("unhealthy", &self.unhealthy)
            .field("calls", &self.calls())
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
            calls: Arc::new(AtomicUsize::new(0)),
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

    /// How many runs have started, across clones.
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    async fn run(&self, req: VideoRequest, cancel: CancellationToken) -> Result<GeneratedClip> {
        req.validate()?;
        if cancel.is_cancelled() {
            return Err(VideoError::Cancelled);
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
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
            vec![frame; req.frames as usize]
        });
        Ok(GeneratedClip {
            bytes: Bytes::from_static(Self::MP4),
            content_type: "video/mp4",
            frames: req.frames,
            fps: req.fps,
            width: req.width,
            height: req.height,
            seed: req.seed.unwrap_or(Self::DEFAULT_SEED),
            raw_frames,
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
