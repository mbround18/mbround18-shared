//! Vector images that are vector only: shapes, paths and gradients, never an embedded picture.
//!
//! [`SvgGenerator`] is the port: describe the generator, check its health, make a
//! [`VectorImage`] from an [`SvgRequest`], and (where the route supports it) revise one.
//! Every result has passed [`VectorPolicy::check`], which parses the raw document and rebuilds
//! it from an allow-list: embedded rasters, `<foreignObject>`, scripts, event handlers and
//! references outside the document can't reach a result. The checker works on its own too,
//! to vet SVG from anywhere.
//!
//! Routes sit behind features, none on by default:
//!
//! - `render`: [`render_png`] and [`outline_text`], with `resvg`.
//! - `mem`: `MemSvgGenerator` returns one fixed document, for tests and local development.
//! - `testkit`: the conformance suite any adapter can run, and an SSIM measure.
//! - `author`: `AuthorGenerator`: a language model writes the SVG, it is rendered, a vision
//!   model critiques the render, and the model revises it; the best round wins. Models plug
//!   in through the `LanguageModel` port: `author-openai` (the OpenAI-compatible API, which
//!   llama.cpp, vLLM and Ollama also serve) and `author-anthropic`.
//! - `trace`: `TraceGenerator`: a picture, given or made by any `mbr-imagegen` generator in a
//!   flat style, traced into layered colour paths with `vtracer`.
//!
//! Every `generate` runs inside an `svggen.generate` span with `svggen.adapter`,
//! `svggen.bytes`, `svggen.removed` and `outcome` (`ok` or the error code). Prompts and
//! documents are never recorded. The crate initialises no subscriber.
//!
//! # Wiring example
//!
//! ```
//! use mbr_svggen::{PolicyMode, VectorPolicy};
//!
//! let policy = VectorPolicy::builder().mode(PolicyMode::Repair).finish();
//! let checked = policy.check(
//!     r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onload="x()">
//!          <rect width="10" height="10" fill="teal"/>
//!          <image href="https://example.com/cat.png"/>
//!        </svg>"#,
//! )?;
//! assert!(!checked.svg.as_str().contains("image"));
//! assert!(!checked.svg.as_str().contains("onload"));
//! assert_eq!(checked.removed.len(), 2);
//! # Ok::<(), mbr_svggen::SvgError>(())
//! ```
#![forbid(unsafe_code)]

/// The README and `llms.md` examples, compiled as doctests.
#[cfg(all(doctest, feature = "mem", feature = "trace", feature = "author"))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
pub struct ReadmeDoctests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mbr_health::{HealthCheck, Status};
use tracing::Instrument;

mod error;
mod policy;
mod types;

#[cfg(feature = "author")]
pub mod author;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "render")]
mod render;
#[cfg(feature = "testkit")]
pub mod testkit;
#[cfg(feature = "trace")]
pub mod trace;

#[cfg(feature = "author")]
pub use author::{AuthorGenerator, LanguageModel, Message, Part, Role};
pub use error::{Result, SvgError};
#[cfg(feature = "mem")]
pub use mem::MemSvgGenerator;
pub use policy::{Checked, VectorPolicy};
#[cfg(feature = "render")]
pub use render::{outline_text, render_png};
pub use tokio_util::sync::CancellationToken;
#[cfg(feature = "trace")]
pub use trace::{TraceGenerator, TraceOptions, trace_picture};
pub use types::{
    DEFAULT_PALETTE, DEFAULT_ROUNDS, Detail, MAX_INSTRUCTION_CHARS, MAX_PROMPT_CHARS,
    MAX_STYLE_CHARS, MAX_STYLES, PALETTE_RANGE, PolicyMode, Provenance, ROUNDS_RANGE, Removed,
    RemovedKind, RoundRecord, Route, SIDE_RANGE, SvgDocument, SvgGeneratorInfo, SvgRequest,
    SvgRevision, TraceRecord, VectorImage,
};

/// Makes vector images. Implementations are cheap to share.
pub trait SvgGenerator: Send + Sync {
    /// The adapter and the models it uses, for provenance.
    fn describe(&self) -> SvgGeneratorInfo;

    /// Whether the backends answer.
    ///
    /// # Errors
    /// [`SvgError::Unreachable`] when one does not.
    fn health(&self) -> impl Future<Output = Result<()>> + Send;

    /// Makes one image. Returns [`SvgError::Cancelled`] promptly after `cancel`.
    ///
    /// # Errors
    /// An [`SvgError`] whose [`code`](SvgError::code) is stable.
    fn generate(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send;

    /// Changes an existing document. Generators that can't return
    /// [`SvgError::Unsupported`], the default.
    ///
    /// # Errors
    /// An [`SvgError`] whose [`code`](SvgError::code) is stable.
    fn revise(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        let _ = (rev, cancel);
        async { Err(SvgError::Unsupported) }
    }
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe form of [`SvgGenerator`], implemented for every generator. Use
/// [`DynSvgGenerator`] rather than this trait directly.
pub trait SvgGeneratorDyn: Send + Sync {
    /// See [`SvgGenerator::describe`].
    fn describe_dyn(&self) -> SvgGeneratorInfo;
    /// See [`SvgGenerator::health`], boxed.
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>>;
    /// See [`SvgGenerator::generate`], boxed.
    fn generate_dyn(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<VectorImage>>;
    /// See [`SvgGenerator::revise`], boxed.
    fn revise_dyn(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<VectorImage>>;
}

impl<T: SvgGenerator> SvgGeneratorDyn for T {
    fn describe_dyn(&self) -> SvgGeneratorInfo {
        self.describe()
    }
    fn health_dyn(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.health())
    }
    fn generate_dyn(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<VectorImage>> {
        Box::pin(self.generate(req, cancel))
    }
    fn revise_dyn(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<VectorImage>> {
        Box::pin(self.revise(rev, cancel))
    }
}

/// A type-erased, cloneable [`SvgGenerator`] for application state. Its health check is named
/// `svggen`.
#[derive(Clone)]
pub struct DynSvgGenerator(Arc<dyn SvgGeneratorDyn>);

impl DynSvgGenerator {
    /// Erase `generator`.
    pub fn new<G: SvgGenerator + 'static>(generator: G) -> Self {
        Self(Arc::new(generator))
    }
}

impl std::fmt::Debug for DynSvgGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DynSvgGenerator")
            .field(&self.0.describe_dyn().adapter)
            .finish()
    }
}

impl SvgGenerator for DynSvgGenerator {
    fn describe(&self) -> SvgGeneratorInfo {
        self.0.describe_dyn()
    }
    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        self.0.health_dyn()
    }
    fn generate(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        self.0.generate_dyn(req, cancel)
    }
    fn revise(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        self.0.revise_dyn(rev, cancel)
    }
}

impl HealthCheck for DynSvgGenerator {
    fn name(&self) -> &'static str {
        "svggen"
    }
    async fn check(&self) -> Status {
        match self.0.health_dyn().await {
            Ok(()) => Status::Up,
            Err(e) => Status::down(e.code()),
        }
    }
}

/// Runs `work` inside the `svggen.generate` (or `svggen.revise`) span and records its outcome.
#[cfg_attr(
    not(any(feature = "mem", feature = "author", feature = "trace")),
    allow(dead_code)
)]
pub(crate) async fn traced<F>(
    op: &'static str,
    adapter: &'static str,
    work: F,
) -> Result<VectorImage>
where
    F: Future<Output = Result<VectorImage>> + Send,
{
    let span = if op == "revise" {
        tracing::info_span!(
            "svggen.revise",
            svggen.adapter = adapter,
            svggen.bytes = tracing::field::Empty,
            svggen.removed = tracing::field::Empty,
            svggen.best_round = tracing::field::Empty,
            outcome = tracing::field::Empty,
        )
    } else {
        tracing::info_span!(
            "svggen.generate",
            svggen.adapter = adapter,
            svggen.bytes = tracing::field::Empty,
            svggen.removed = tracing::field::Empty,
            svggen.best_round = tracing::field::Empty,
            outcome = tracing::field::Empty,
        )
    };
    let result = work.instrument(span.clone()).await;
    match &result {
        Ok(image) => {
            span.record("svggen.bytes", image.svg.len());
            span.record(
                "svggen.removed",
                image
                    .provenance
                    .removed
                    .iter()
                    .map(|r| u64::from(r.count))
                    .sum::<u64>(),
            );
            if let Some(best) = image.provenance.best_round {
                span.record("svggen.best_round", best + 1);
            }
            span.record("outcome", "ok");
        }
        Err(e) => {
            span.record("outcome", e.code());
        }
    }
    result
}

/// Returns `Cancelled` if `cancel` has fired.
#[cfg_attr(
    not(any(feature = "mem", feature = "author", feature = "trace")),
    allow(dead_code)
)]
pub(crate) fn check_cancel(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(SvgError::Cancelled)
    } else {
        Ok(())
    }
}
