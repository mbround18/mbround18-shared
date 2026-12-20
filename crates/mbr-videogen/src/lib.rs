//! One short clip for a description, or for a picture and a description, behind one port.
//!
//! [`VideoGenerator`] is the port: describe the generator, check its health, and make one
//! clip from a [`VideoRequest`] and a [`CancellationToken`]. It has the same shape and the
//! same error codes as `mbr-imagegen`'s `ImageGenerator`. Adapters sit behind features, none
//! on by default:
//!
//! - `mem`: `MemVideoGenerator` returns one fixed 9-frame MP4, with switches to be slow,
//!   fail or be unreachable, for tests and local development.
//! - `testkit`: `testkit` is the conformance suite any adapter, yours included, can run.
//! - `local`: `LocalVideoGenerator` runs LTX-Video 0.9.8 2B distilled in this process: on a
//!   CPU (tests only), or on an NVIDIA GPU with `local-cuda` (and `local-flash-attn` for
//!   fused attention).
//!
//! [`DynVideoGenerator`] is the cloneable handle for application state; it also implements
//! [`mbr_health::HealthCheck`] (named `videogen`).
//!
//! Every `generate` runs inside a `videogen.generate` span with `videogen.adapter`,
//! `videogen.width`, `videogen.height`, `videogen.frames`, `videogen.seed`, `videogen.bytes`
//! and `outcome` (`ok` or the error code); `health` inside `videogen.health`. The description,
//! the negative description and the picture are never recorded, and errors never carry them.
//! The crate initialises no subscriber.
//!
//! # Wiring example
//!
//! ```
//! # #[cfg(feature = "mem")]
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use mbr_videogen::{
//!     CancellationToken, DynVideoGenerator, MemVideoGenerator, VideoGenerator, VideoRequest,
//! };
//!
//! let generator = DynVideoGenerator::new(MemVideoGenerator::new()); // cheap to clone
//! let request = VideoRequest::new("a fox runs through snow", 768, 512, 97, 8 << 20)
//!     .with_seed(7)
//!     .with_run_label("job-42");
//! let clip = generator.generate(request, CancellationToken::new()).await?;
//! assert_eq!(clip.content_type, "video/mp4");
//! # Ok(()) }
//! # #[cfg(not(feature = "mem"))]
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

/// The README and `llms.md` examples, compiled as doctests (they use every CPU feature, as
/// the Makefile's `VIDEOGEN_CPU` pass builds them).
#[cfg(all(
    doctest,
    feature = "mem",
    feature = "testkit",
    feature = "local",
    feature = "compose"
))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
pub struct ReadmeDoctests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mbr_health::{HealthCheck, Status};
use tracing::Instrument;

#[cfg(feature = "compose")]
pub mod compose;
mod error;
mod looping;
mod types;

#[cfg(feature = "local")]
pub mod local;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "testkit")]
pub mod testkit;

#[cfg(feature = "compose")]
pub use compose::{Scene, SceneClip, SceneProgress};
pub use error::{Result, VideoError};
#[cfg(feature = "local")]
pub use local::{LoadError, LocalVideoGenerator, LocalVideoGeneratorBuilder};
pub use looping::{ClipPlan, crossfade_loop};
#[cfg(feature = "mem")]
pub use mem::MemVideoGenerator;
pub use tokio_util::sync::CancellationToken;
pub use types::{DEFAULT_FPS, GeneratedClip, MAX_FPS, VideoGeneratorInfo, VideoRequest, VideoTier};

/// Makes one clip. Implementations are cheap to share.
pub trait VideoGenerator: Send + Sync {
    /// The adapter, the model, its licence and the weights' fingerprint, for provenance.
    fn describe(&self) -> VideoGeneratorInfo;

    /// Whether the generator can work.
    ///
    /// # Errors
    /// [`VideoError::Unreachable`] when it cannot.
    fn health(&self) -> impl Future<Output = Result<()>> + Send;

    /// Makes one clip. Returns [`VideoError::Cancelled`] promptly after `cancel`, having
    /// stopped only its own run.
    ///
    /// # Errors
    /// A [`VideoError`] whose [`code`](VideoError::code) is stable.
    fn generate(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedClip>> + Send;
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe form of [`VideoGenerator`], implemented for every generator. Use
/// [`DynVideoGenerator`] rather than this trait directly.
pub trait VideoGeneratorDyn: Send + Sync {
    /// See [`VideoGenerator::describe`].
    fn describe_dyn(&self) -> VideoGeneratorInfo;
    /// See [`VideoGenerator::health`], boxed.
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>>;
    /// See [`VideoGenerator::generate`], boxed.
    fn generate_dyn(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<GeneratedClip>>;
}

impl<T: VideoGenerator> VideoGeneratorDyn for T {
    fn describe_dyn(&self) -> VideoGeneratorInfo {
        self.describe()
    }
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.health())
    }
    fn generate_dyn(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<GeneratedClip>> {
        Box::pin(self.generate(req, cancel))
    }
}

/// A type-erased, cloneable [`VideoGenerator`] for application state, chosen at runtime. Its
/// health check is named `videogen` and reports `Down` with the error code.
#[derive(Clone)]
pub struct DynVideoGenerator(Arc<dyn VideoGeneratorDyn>);

impl DynVideoGenerator {
    /// Erase `generator`.
    pub fn new<G: VideoGenerator + 'static>(generator: G) -> Self {
        Self(Arc::new(generator))
    }

    /// Share an already-boxed generator.
    #[must_use]
    pub fn from_arc(generator: Arc<dyn VideoGeneratorDyn>) -> Self {
        Self(generator)
    }
}

impl std::fmt::Debug for DynVideoGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DynVideoGenerator")
            .field(&self.0.describe_dyn().adapter)
            .finish()
    }
}

impl VideoGenerator for DynVideoGenerator {
    fn describe(&self) -> VideoGeneratorInfo {
        self.0.describe_dyn()
    }
    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        self.0.health_dyn()
    }
    fn generate(
        &self,
        req: VideoRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedClip>> + Send {
        self.0.generate_dyn(req, cancel)
    }
}

impl HealthCheck for DynVideoGenerator {
    fn name(&self) -> &'static str {
        "videogen"
    }
    async fn check(&self) -> Status {
        match self.0.health_dyn().await {
            Ok(()) => Status::Up,
            Err(e) => Status::down(e.code()),
        }
    }
}

/// Runs `health` inside the `videogen.health` span.
#[cfg_attr(not(any(feature = "mem", feature = "local")), allow(dead_code))]
pub(crate) async fn traced_health<F>(adapter: &'static str, health: F) -> Result<()>
where
    F: Future<Output = Result<()>> + Send,
{
    let span = tracing::debug_span!(
        "videogen.health",
        videogen.adapter = adapter,
        outcome = tracing::field::Empty
    );
    let result = health.instrument(span.clone()).await;
    span.record("outcome", outcome(result.as_ref().copied()));
    result
}

/// Runs `generate` inside the `videogen.generate` span and records its outcome.
#[cfg_attr(not(any(feature = "mem", feature = "local")), allow(dead_code))]
pub(crate) async fn traced<F>(
    adapter: &'static str,
    req: &VideoRequest,
    generate: F,
) -> Result<GeneratedClip>
where
    F: Future<Output = Result<GeneratedClip>> + Send,
{
    let span = tracing::info_span!(
        "videogen.generate",
        videogen.adapter = adapter,
        videogen.width = req.width,
        videogen.height = req.height,
        videogen.frames = req.frames,
        videogen.image = req.image.is_some(),
        videogen.seed = tracing::field::Empty,
        videogen.bytes = tracing::field::Empty,
        videogen.tier = tracing::field::Empty,
        videogen.model = tracing::field::Empty,
        outcome = tracing::field::Empty,
    );
    let result = generate.instrument(span.clone()).await;
    if let Ok(clip) = &result {
        span.record("videogen.seed", clip.seed);
        span.record("videogen.bytes", clip.bytes.len());
        if let Some(tier) = clip.tier {
            span.record("videogen.tier", tier.as_str());
        }
        span.record("videogen.model", clip.model.as_str());
    }
    span.record("outcome", outcome(result.as_ref().map(|_| ())));
    result
}

const fn outcome(result: std::result::Result<(), &VideoError>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(e) => e.code(),
    }
}
