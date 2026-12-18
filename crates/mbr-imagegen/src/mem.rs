//! `MemGenerator`: one fixed PNG, no GPU, for tests and local development.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;

use crate::{
    CancellationToken, GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo,
    ImageGenerator, Result, traced, traced_health,
};

/// A generator that returns [`MemGenerator::PNG`] for every successful request.
///
/// Switches make it slow ([`with_delay`](Self::with_delay)), fail with a chosen error
/// ([`failing`](Self::failing)), run out of memory or be unreachable. It honours cancellation
/// like a real backend: a delayed run returns [`GenerateError::Cancelled`] as soon as its token
/// is cancelled. Clones share the run counter.
#[derive(Debug, Clone)]
pub struct MemGenerator {
    delay: Option<Duration>,
    failure: Option<GenerateError>,
    model_label: String,
    runs: Arc<AtomicUsize>,
}

impl Default for MemGenerator {
    fn default() -> Self {
        Self {
            delay: None,
            failure: None,
            model_label: "In-memory generator".to_owned(),
            runs: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl MemGenerator {
    /// A valid 1×1 PNG, returned for every successful request.
    pub const PNG: &'static [u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// The seed reported when the request has none.
    pub const DEFAULT_SEED: u64 = 42;

    /// A generator that answers at once.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes `delay` to make each picture. `Duration::MAX` never finishes.
    #[must_use]
    pub const fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// The model label [`describe`](ImageGenerator::describe) reports.
    #[must_use]
    pub fn with_model_label(mut self, label: impl Into<String>) -> Self {
        self.model_label = label.into();
        self
    }

    /// Fails every run with `error`, after the delay.
    #[must_use]
    pub fn failing(mut self, error: GenerateError) -> Self {
        self.failure = Some(error);
        self
    }

    /// Fails every run with [`GenerateError::OutOfMemory`].
    #[must_use]
    pub fn out_of_memory(self) -> Self {
        self.failing(GenerateError::OutOfMemory)
    }

    /// Fails health checks and runs with [`GenerateError::Unreachable`].
    #[must_use]
    pub fn unreachable(self) -> Self {
        self.failing(GenerateError::Unreachable)
    }

    /// How many runs have started, across clones.
    #[must_use]
    pub fn runs(&self) -> usize {
        self.runs.load(Ordering::SeqCst)
    }

    async fn run(&self, req: GenerateRequest, cancel: CancellationToken) -> Result<GeneratedImage> {
        req.validate()?;
        if cancel.is_cancelled() {
            return Err(GenerateError::Cancelled);
        }
        self.runs.fetch_add(1, Ordering::SeqCst);
        if let Some(delay) = self.delay {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(GenerateError::Cancelled),
                () = sleep(delay) => {}
            }
        }
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if Self::PNG.len() as u64 > req.max_bytes {
            return Err(GenerateError::BadOutput(
                "the picture is larger than the byte cap".into(),
            ));
        }
        Ok(GeneratedImage {
            bytes: Bytes::from_static(Self::PNG),
            content_type: "image/png".to_owned(),
            seed_used: Some(req.seed.unwrap_or(Self::DEFAULT_SEED)),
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

impl ImageGenerator for MemGenerator {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: "mem",
            model_label: self.model_label.clone(),
            workflow_fingerprint: None,
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        let result = match self.failure {
            Some(GenerateError::Unreachable) => Err(GenerateError::Unreachable),
            _ => Ok(()),
        };
        traced_health("mem", std::future::ready(result))
    }

    async fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> Result<GeneratedImage> {
        let span_req = req.clone();
        traced("mem", &span_req, self.run(req, cancel)).await
    }
}
