//! The delivery port and its runtime-enabled fan-out (FR-602).

use std::fmt;
use std::future::{Future, ready};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::{ExportError, Result};

/// Where records go: a CRM, a contacts list, a webhook. Run it from a domain-event consumer,
/// never inside the capture request; the consumer retries failures (`nak` with backoff).
pub trait ExportSink<R>: Send + Sync {
    /// The sink's name, also its runtime flag key.
    fn name(&self) -> &str;
    /// Deliver one record.
    fn deliver(&self, record: &R) -> impl Future<Output = Result<()>> + Send;
}

impl<R, S: ExportSink<R> + ?Sized> ExportSink<R> for Arc<S> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn deliver(&self, record: &R) -> impl Future<Output = Result<()>> + Send {
        (**self).deliver(record)
    }
}

/// How one sink fared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DeliveryOutcome {
    /// The sink accepted the record.
    Delivered,
    /// The sink is disabled.
    Skipped,
    /// The sink failed; the message is the error's.
    Failed(String),
}

/// One sink's result from [`Sinks::dispatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Delivery {
    /// [`ExportSink::name`].
    pub sink: String,
    /// What happened.
    pub outcome: DeliveryOutcome,
}

impl Delivery {
    /// Not failed (delivered or skipped).
    #[must_use]
    pub const fn is_ok(&self) -> bool {
        !matches!(self.outcome, DeliveryOutcome::Failed(_))
    }
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// [`ExportSink`] made object-safe, so [`Sinks`] can hold different adapters.
trait DynSink<R>: Send + Sync {
    fn name(&self) -> &str;
    fn deliver<'a>(&'a self, record: &'a R) -> BoxFuture<'a, Result<()>>;
}

impl<R, S: ExportSink<R>> DynSink<R> for S {
    fn name(&self) -> &str {
        ExportSink::name(self)
    }

    fn deliver<'a>(&'a self, record: &'a R) -> BoxFuture<'a, Result<()>> {
        Box::pin(ExportSink::deliver(self, record))
    }
}

type Enabled = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Sinks plus a runtime `enabled(name)` predicate (wire it to `mbr-flags`), checked on every
/// dispatch.
pub struct Sinks<R> {
    sinks: Vec<Box<dyn DynSink<R>>>,
    enabled: Enabled,
}

impl<R> fmt::Debug for Sinks<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sinks")
            .field("sinks", &self.names())
            .finish_non_exhaustive()
    }
}

impl<R: Sync + 'static> Sinks<R> {
    /// No sinks yet; `enabled(name)` decides per dispatch whether a sink runs.
    #[must_use]
    pub fn new(enabled: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        Self {
            sinks: Vec::new(),
            enabled: Box::new(enabled),
        }
    }

    /// Add a sink; sinks run in the order added.
    #[must_use]
    #[allow(clippy::should_implement_trait)] // the contract's name (contracts/rust-api.md)
    pub fn add(mut self, sink: impl ExportSink<R> + 'static) -> Self {
        self.sinks.push(Box::new(sink));
        self
    }

    /// Deliver `record` to each enabled sink once, in order. Never fails as a whole: a failing
    /// sink is reported as [`DeliveryOutcome::Failed`] and the rest still run.
    pub async fn dispatch(&self, record: &R) -> Vec<Delivery> {
        let mut out = Vec::with_capacity(self.sinks.len());
        for sink in &self.sinks {
            let name = sink.name();
            let outcome = if (self.enabled)(name) {
                match sink.deliver(record).await {
                    Ok(()) => DeliveryOutcome::Delivered,
                    Err(e) => DeliveryOutcome::Failed(e.to_string()),
                }
            } else {
                DeliveryOutcome::Skipped
            };
            out.push(Delivery {
                sink: name.to_owned(),
                outcome,
            });
        }
        out
    }
}

impl<R> Sinks<R> {
    /// The sinks' names, in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.sinks.iter().map(|s| s.name()).collect()
    }
}

/// An in-memory sink that records what it was given. Clones share the record list.
#[derive(Debug)]
pub struct MemSink<R> {
    name: String,
    seen: Arc<Mutex<Vec<R>>>,
}

impl<R> Clone for MemSink<R> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            seen: Arc::clone(&self.seen),
        }
    }
}

impl<R: Clone> MemSink<R> {
    /// An empty sink called `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Every record delivered so far, in order.
    #[must_use]
    pub fn delivered(&self) -> Vec<R> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl<R: Clone + Send + Sync> ExportSink<R> for MemSink<R> {
    fn name(&self) -> &str {
        &self.name
    }

    fn deliver(&self, record: &R) -> impl Future<Output = Result<()>> + Send {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record.clone());
        ready(Ok(()))
    }
}

/// A sink that always fails, for testing that failures stay contained. Clones share the
/// call count.
#[derive(Debug, Clone)]
pub struct FailingSink {
    name: String,
    message: String,
    calls: Arc<AtomicUsize>,
}

impl FailingSink {
    /// A sink called `name` that fails with `message`.
    #[must_use]
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// How many deliveries were attempted.
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl<R: Sync> ExportSink<R> for FailingSink {
    fn name(&self) -> &str {
        &self.name
    }

    fn deliver(&self, _record: &R) -> impl Future<Output = Result<()>> + Send {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ready(Err(ExportError::Sink {
            sink: self.name.clone(),
            message: self.message.clone(),
        }))
    }
}
