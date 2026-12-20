//! In-memory telemetry for tests (research R14).
//!
//! [`in_memory`] builds the same layer stack as `init`, but installs it with
//! `tracing::subscriber::set_default` (scoped to the current thread, released when the
//! [`Guard`] drops) and exports spans and logs synchronously into memory. It never touches the
//! process-global `init` state, so many tests in one binary can each have their own.
//!
//! ```
//! use mbr_telemetry::testing::in_memory;
//!
//! let telemetry = in_memory();
//! {
//!     let _span = tracing::info_span!("work").entered();
//!     tracing::info!("hello");
//! }
//! assert_eq!(telemetry.spans.named("work").len(), 1);
//! assert!(telemetry.logs.records().iter().any(|r| r.body == "hello"));
//! ```

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use opentelemetry::logs::AnyValue;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::logs::{LogBatch, LogExporter, SdkLogRecord, SdkLoggerProvider};
use opentelemetry_sdk::trace::{SdkTracerProvider, SpanData, SpanExporter};

use crate::config::TelemetryConfig;
use crate::guard::{Guard, Providers};
use crate::{exporters, resource, subscriber};

/// A scoped telemetry stack plus handles to what it exported.
#[derive(Debug)]
pub struct TestTelemetry {
    /// Drop or `shutdown().await` it exactly like a production guard.
    pub guard: Guard,
    /// Finished spans.
    pub spans: SpanSink,
    /// Emitted log records (everything the OTLP log bridge would have shipped).
    pub logs: LogSink,
}

/// Finished spans captured by [`in_memory`]. Records survive shutdown.
#[derive(Debug, Clone, Default)]
pub struct SpanSink {
    spans: Arc<Mutex<Vec<SpanData>>>,
    shutdowns: Arc<AtomicUsize>,
}

impl SpanSink {
    /// Every finished span so far, oldest first.
    #[must_use]
    pub fn finished(&self) -> Vec<SpanData> {
        self.spans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Finished spans with exactly this name.
    #[must_use]
    pub fn named(&self, name: &str) -> Vec<SpanData> {
        self.finished()
            .into_iter()
            .filter(|span| span.name == name)
            .collect()
    }

    /// Forget every captured span.
    pub fn clear(&self) {
        self.spans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// How many times the span exporter has been shut down. One after the guard flushed.
    #[must_use]
    pub fn shutdown_calls(&self) -> usize {
        self.shutdowns.load(Ordering::Acquire)
    }
}

impl SpanExporter for SpanSink {
    fn export(&self, batch: Vec<SpanData>) -> impl Future<Output = OTelSdkResult> + Send {
        self.spans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(batch);
        std::future::ready(Ok(()))
    }

    fn shutdown_with_timeout(&self, _timeout: Duration) -> OTelSdkResult {
        self.shutdowns.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}

/// One log record as the OTLP log bridge would have shipped it, flattened for assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// The `tracing` target.
    pub target: String,
    /// `ERROR`, `WARN`, `INFO`, `DEBUG` or `TRACE`.
    pub severity: String,
    /// The `message` field.
    pub body: String,
    /// Every other field, rendered as text.
    pub attributes: BTreeMap<String, String>,
}

impl LogRecord {
    fn from_sdk(record: &SdkLogRecord) -> Self {
        Self {
            target: record.target().map_or_default(ToString::to_string),
            severity: record.severity_text().unwrap_or_default().to_owned(),
            body: record.body().map_or_default(render),
            attributes: record
                .attributes_iter()
                .map(|(key, value)| (key.as_str().to_owned(), render(value)))
                .collect(),
        }
    }
}

fn render(value: &AnyValue) -> String {
    match value {
        AnyValue::Int(v) => v.to_string(),
        AnyValue::Double(v) => v.to_string(),
        AnyValue::String(v) => v.to_string(),
        AnyValue::Boolean(v) => v.to_string(),
        other => format!("{other:?}"),
    }
}

/// Log records captured by [`in_memory`]. Records survive shutdown.
#[derive(Debug, Clone, Default)]
pub struct LogSink {
    records: Arc<Mutex<Vec<LogRecord>>>,
}

impl LogSink {
    /// Every emitted record so far, oldest first.
    #[must_use]
    pub fn records(&self) -> Vec<LogRecord> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Records whose target starts with `prefix`.
    #[must_use]
    pub fn with_target(&self, prefix: &str) -> Vec<LogRecord> {
        self.records()
            .into_iter()
            .filter(|record| record.target.starts_with(prefix))
            .collect()
    }

    /// Forget every captured record.
    pub fn clear(&self) {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

impl LogExporter for LogSink {
    fn export(&self, batch: LogBatch<'_>) -> impl Future<Output = OTelSdkResult> + Send {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(batch.iter().map(|(record, _)| LogRecord::from_sdk(record)));
        std::future::ready(Ok(()))
    }
}

/// In-memory telemetry with a default config (service `test`, console to stderr).
#[must_use]
pub fn in_memory() -> TestTelemetry {
    in_memory_with(&TelemetryConfig::builder().service_name("test").finish())
}

/// In-memory telemetry honouring `config` (log filter, format, sink, sampler, resource).
/// The endpoint and protocol are ignored: nothing leaves the process.
#[must_use]
pub fn in_memory_with(config: &TelemetryConfig) -> TestTelemetry {
    crate::propagation::install_propagator();
    let resource = resource::build(config);

    let spans = SpanSink::default();
    let tracer = SdkTracerProvider::builder()
        .with_resource(resource.clone())
        .with_sampler(exporters::sampler(config))
        .with_simple_exporter(spans.clone())
        .build();

    let logs = LogSink::default();
    let logger = SdkLoggerProvider::builder()
        .with_resource(resource)
        .with_simple_exporter(logs.clone())
        .build();

    let providers = Providers {
        tracer: Some(tracer),
        meter: None,
        logger: Some(logger),
    };
    let mut deferred = subscriber::Deferred::default();
    let stack = subscriber::compose(config, Some(&providers), &mut deferred);
    keep_callsites_interested();
    let scoped = tracing::subscriber::set_default(stack);
    for message in deferred.0 {
        tracing::warn!(target: crate::INIT_TARGET, "{message}");
    }

    let mut guard = Guard::with_providers(providers);
    guard.scoped = Some(scoped);
    TestTelemetry { guard, spans, logs }
}

/// Keeps one always-interested subscriber registered for the whole process.
///
/// `tracing` caches, per callsite, whether any registered subscriber is interested. A callsite
/// first reached on a thread with no subscriber can cache "never" at the moment another thread
/// installs its own, and that thread's capture then misses the event. With this one held, the
/// cache can only say "always", so each thread's own default decides. It is nobody's default,
/// so it records nothing and leaves the global default free.
fn keep_callsites_interested() {
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::registry()));
}
