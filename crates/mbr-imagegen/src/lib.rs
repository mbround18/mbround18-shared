//! One picture for a description at a size, behind one port.
//!
//! [`ImageGenerator`] is the port: describe the generator, check its health, and generate one
//! picture from a [`GenerateRequest`] and a [`CancellationToken`]. Adapters sit behind
//! features, none on by default:
//!
//! - `comfyui`: [`ComfyUi`] drives a `ComfyUI` over its HTTP API. Cancelling stops only its own
//!   run: it is interrupted if it is executing and removed from the queue if it is waiting.
//! - `sd-server`: [`SdServer`] asks a running `sd-server` (`stable-diffusion.cpp`), and can
//!   draw from reference pictures ([`GenerateRequest::with_references`]).
//! - `mem`: [`MemGenerator`] returns one fixed PNG, with switches to be slow, fail, run out of
//!   memory or be unreachable, for tests and local development.
//! - `testkit`: [`testkit`] is the conformance suite any adapter, yours included, can run.
//! - `local`: `LocalGenerator` runs Z-Image-Turbo in this process: on a CPU (tests only), or
//!   on an NVIDIA GPU with `local-cuda` (and `local-flash-attn` for fused attention). One job at
//!   a time; a concurrent call is `Busy`. See `docs/guides/imagegen-local.md`.
//! - `upscale`: `Upscaler` takes a picture to 4K or 8K by tiled upscale-and-refine on a
//!   `LocalGenerator`'s models.
//!
//! [`workflow::Workflow`] loads a `ComfyUI` API-format workflow with `$prompt`, `$negative_prompt`,
//! `$seed`, `$width` and `$height` placeholders, filled as typed values in the parsed tree.
//! [`DynImageGenerator`] is the cloneable handle for application state; it also implements
//! [`mbr_health::HealthCheck`] (named `imagegen`).
//!
//! Every `generate` runs inside an `imagegen.generate` span with `imagegen.adapter`,
//! `imagegen.width`, `imagegen.height`, `imagegen.seed`, `imagegen.bytes` and `outcome` (`ok`
//! or the error code); `health` inside `imagegen.health`. The prompt, the negative prompt, the
//! backend address and the image bytes are never recorded, and errors never carry them. The
//! crate initialises no subscriber.
//!
//! # Wiring example
//!
//! ```no_run
//! # #[cfg(feature = "comfyui")]
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! use mbr_imagegen::workflow::Workflow;
//! use mbr_imagegen::{CancellationToken, ComfyUi, DynImageGenerator, GenerateRequest, ImageGenerator};
//!
//! // Once at start-up: a workflow exported with "Save (API Format)", marked with placeholders.
//! let workflow = Workflow::load(&std::fs::read("flux-schnell.api.json")?, None)?;
//! let comfy = ComfyUi::new("http://127.0.0.1:8188".parse()?, workflow, "FLUX.1 [schnell] fp8")?;
//! let generator = DynImageGenerator::new(comfy); // cheap to clone into app state
//!
//! let request = GenerateRequest::new("a crowned stag in a misty forest", 832, 1216, 8 << 20)
//!     .with_run_label("job-42");
//! let cancel = CancellationToken::new(); // cancel() stops only this run
//! let image = generator.generate(request, cancel).await?;
//! std::fs::write("stag.png", &image.bytes)?;
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

/// The README and `llms.md` examples, compiled as doctests.
#[cfg(all(
    doctest,
    feature = "comfyui",
    feature = "sd-server",
    feature = "mem",
    feature = "local",
    feature = "upscale"
))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
pub struct ReadmeDoctests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mbr_health::{HealthCheck, Status};
use tracing::Instrument;

mod error;
mod types;
pub mod workflow;

#[cfg(feature = "comfyui")]
mod comfyui;
#[cfg(feature = "local")]
pub mod local;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "sd-server")]
mod sd_server;
#[cfg(feature = "testkit")]
pub mod testkit;
#[cfg(feature = "upscale")]
pub mod upscale;

#[cfg(feature = "comfyui")]
pub use comfyui::{ComfyUi, ComfyUiBuilder};
pub use error::{GenerateError, MAX_REASON_CHARS, Result, redact};
#[cfg(feature = "local")]
pub use local::{
    ConvertReport, LoadError, LocalGenerator, LocalGeneratorBuilder, RefineStrength,
    TextEncoderMode, convert_to_bf16,
};
#[cfg(feature = "mem")]
pub use mem::MemGenerator;
#[cfg(feature = "sd-server")]
pub use sd_server::{SdServer, SdServerBuilder};
pub use tokio_util::sync::CancellationToken;
pub use types::{GenerateRequest, GeneratedImage, GeneratorInfo};
#[cfg(feature = "upscale")]
pub use upscale::{UpscaleRequest, Upscaler};

/// Makes one picture for a description at a size. Implementations are cheap to share.
pub trait ImageGenerator: Send + Sync {
    /// The adapter, the model label and the workflow fingerprint, for provenance.
    fn describe(&self) -> GeneratorInfo;

    /// Whether the backend answers.
    ///
    /// # Errors
    /// [`GenerateError::Unreachable`] when it does not.
    fn health(&self) -> impl Future<Output = Result<()>> + Send;

    /// Makes one picture. Returns [`GenerateError::Cancelled`] promptly after `cancel`, having
    /// stopped only its own run.
    ///
    /// # Errors
    /// A [`GenerateError`] whose [`code`](GenerateError::code) is stable.
    fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedImage>> + Send;
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe form of [`ImageGenerator`], implemented for every generator. Use
/// [`DynImageGenerator`] rather than this trait directly.
pub trait ImageGeneratorDyn: Send + Sync {
    /// See [`ImageGenerator::describe`].
    fn describe_dyn(&self) -> GeneratorInfo;
    /// See [`ImageGenerator::health`], boxed.
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>>;
    /// See [`ImageGenerator::generate`], boxed.
    fn generate_dyn(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<GeneratedImage>>;
}

impl<T: ImageGenerator> ImageGeneratorDyn for T {
    fn describe_dyn(&self) -> GeneratorInfo {
        self.describe()
    }
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.health())
    }
    fn generate_dyn(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<GeneratedImage>> {
        Box::pin(self.generate(req, cancel))
    }
}

/// A type-erased, cloneable [`ImageGenerator`] for application state, chosen at runtime. Its
/// health check is named `imagegen` and reports `Down` with the error code.
#[derive(Clone)]
pub struct DynImageGenerator(Arc<dyn ImageGeneratorDyn>);

impl DynImageGenerator {
    /// Erase `generator`.
    pub fn new<G: ImageGenerator + 'static>(generator: G) -> Self {
        Self(Arc::new(generator))
    }

    /// Share an already-boxed generator.
    #[must_use]
    pub fn from_arc(generator: Arc<dyn ImageGeneratorDyn>) -> Self {
        Self(generator)
    }
}

impl std::fmt::Debug for DynImageGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DynImageGenerator")
            .field(&self.0.describe_dyn().adapter)
            .finish()
    }
}

impl ImageGenerator for DynImageGenerator {
    fn describe(&self) -> GeneratorInfo {
        self.0.describe_dyn()
    }
    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        self.0.health_dyn()
    }
    fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedImage>> + Send {
        self.0.generate_dyn(req, cancel)
    }
}

impl HealthCheck for DynImageGenerator {
    fn name(&self) -> &'static str {
        "imagegen"
    }
    async fn check(&self) -> Status {
        match self.0.health_dyn().await {
            Ok(()) => Status::Up,
            Err(e) => Status::down(e.code()),
        }
    }
}

/// `sha256:` followed by the lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_fingerprint(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("sha256:{}", hex::encode(sha2::Sha256::digest(bytes)))
}

/// A seed when none was asked for: 32 random bits, as `ComfyUI`'s samplers take.
#[cfg_attr(
    not(any(feature = "comfyui", feature = "sd-server", feature = "local")),
    allow(dead_code)
)]
pub(crate) fn random_seed() -> u64 {
    getrandom::u32().map_or_else(
        |_| {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            u64::from(nanos)
        },
        u64::from,
    )
}

/// Runs `health` inside the `imagegen.health` span.
#[cfg_attr(
    not(any(
        feature = "comfyui",
        feature = "sd-server",
        feature = "mem",
        feature = "local"
    )),
    allow(dead_code)
)]
pub(crate) async fn traced_health<F>(adapter: &'static str, health: F) -> Result<()>
where
    F: Future<Output = Result<()>> + Send,
{
    let span = tracing::debug_span!(
        "imagegen.health",
        imagegen.adapter = adapter,
        outcome = tracing::field::Empty
    );
    let result = health.instrument(span.clone()).await;
    span.record("outcome", outcome(result.as_ref().copied()));
    result
}

/// Runs `generate` inside the `imagegen.generate` span and records its outcome.
#[cfg_attr(
    not(any(
        feature = "comfyui",
        feature = "sd-server",
        feature = "mem",
        feature = "local"
    )),
    allow(dead_code)
)]
pub(crate) async fn traced<F>(
    adapter: &'static str,
    req: &GenerateRequest,
    generate: F,
) -> Result<GeneratedImage>
where
    F: Future<Output = Result<GeneratedImage>> + Send,
{
    let span = tracing::info_span!(
        "imagegen.generate",
        imagegen.adapter = adapter,
        imagegen.width = req.width,
        imagegen.height = req.height,
        imagegen.seed = tracing::field::Empty,
        imagegen.bytes = tracing::field::Empty,
        outcome = tracing::field::Empty,
    );
    let result = generate.instrument(span.clone()).await;
    if let Ok(image) = &result {
        if let Some(seed) = image.seed_used {
            span.record("imagegen.seed", seed);
        }
        span.record("imagegen.bytes", image.bytes.len());
    }
    span.record("outcome", outcome(result.as_ref().map(|_| ())));
    result
}

const fn outcome(result: std::result::Result<(), &GenerateError>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(e) => e.code(),
    }
}
