//! The [`HealthChecks`] registry: hard/soft classification, concurrent execution with
//! per-check timeout and panic isolation, and aggregation into a [`Report`].

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::future::join_all;
use tokio::time::Instant;
use tracing::Instrument as _;

use crate::check::{DynHealthCheck, HealthCheck, Status};
use crate::report::{CheckResult, HealthFormat, Kind, Report};

struct Entry {
    name: Cow<'static, str>,
    kind: Kind,
    check: Arc<dyn DynHealthCheck>,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Inner {
    entries: Vec<Entry>,
    timeout: Duration,
    format: HealthFormat,
    now: fn() -> SystemTime,
}

/// Builder returned by [`HealthChecks::new`].
#[derive(Debug)]
pub struct HealthChecksBuilder {
    inner: Inner,
}

impl HealthChecksBuilder {
    fn push(mut self, name: Cow<'static, str>, kind: Kind, check: Arc<dyn DynHealthCheck>) -> Self {
        assert!(
            !self.inner.entries.iter().any(|e| e.name == name),
            "duplicate health check name {name:?}"
        );
        self.inner.entries.push(Entry { name, kind, check });
        self
    }

    /// Register a check whose `Down` fails readiness.
    ///
    /// # Panics
    /// If `name` is already registered (a configuration error, caught at startup).
    #[must_use]
    pub fn hard(
        self,
        name: impl Into<Cow<'static, str>>,
        check: impl HealthCheck + 'static,
    ) -> Self {
        self.push(name.into(), Kind::Hard, Arc::new(check))
    }

    /// Register a check whose `Down` only degrades.
    ///
    /// # Panics
    /// If `name` is already registered (a configuration error, caught at startup).
    #[must_use]
    pub fn soft(
        self,
        name: impl Into<Cow<'static, str>>,
        check: impl HealthCheck + 'static,
    ) -> Self {
        self.push(name.into(), Kind::Soft, Arc::new(check))
    }

    /// Per-check timeout (default 5 s). A check that exceeds it reports
    /// `Down("timeout after {d}")`.
    #[must_use]
    pub const fn timeout(mut self, d: Duration) -> Self {
        self.inner.timeout = d;
        self
    }

    /// Readiness body format (default [`HealthFormat::Text`]).
    #[must_use]
    pub const fn format(mut self, f: HealthFormat) -> Self {
        self.inner.format = f;
        self
    }

    /// Source of the report timestamp (default [`SystemTime::now`]); tests pin it.
    #[must_use]
    pub const fn now_fn(mut self, f: fn() -> SystemTime) -> Self {
        self.inner.now = f;
        self
    }

    /// Freeze the registry.
    #[must_use]
    pub fn finish(self) -> HealthChecks {
        HealthChecks(Arc::new(self.inner))
    }
}

/// An immutable, cheaply cloneable set of registered checks.
#[derive(Clone, Debug)]
pub struct HealthChecks(Arc<Inner>);

impl HealthChecks {
    /// Start building a registry.
    #[must_use]
    #[allow(clippy::new_ret_no_self)] // the data model names the builder entry point `new`
    pub fn new() -> HealthChecksBuilder {
        HealthChecksBuilder {
            inner: Inner {
                entries: Vec::new(),
                timeout: Duration::from_secs(5),
                format: HealthFormat::default(),
                now: SystemTime::now,
            },
        }
    }

    /// Configured body format.
    #[must_use]
    pub fn format(&self) -> HealthFormat {
        self.0.format
    }

    /// `true` when no check is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.entries.is_empty()
    }

    /// Run every check concurrently, each on its own task under the configured timeout.
    ///
    /// A panicking check reports `Down("panicked")`; a slow one `Down("timeout after ..")` and
    /// its task is aborted. Must be called inside a Tokio runtime.
    pub async fn run(&self) -> Report {
        let timeout = self.0.timeout;
        let results = join_all(self.0.entries.iter().map(|entry| {
            let check = Arc::clone(&entry.check);
            let name = entry.name.clone();
            let kind = entry.kind;
            async move {
                let span = tracing::info_span!(
                    "health.check",
                    name = %name,
                    status = tracing::field::Empty,
                    duration_ms = tracing::field::Empty,
                );
                let start = Instant::now();
                let mut task =
                    tokio::spawn(async move { check.check_dyn().await }.instrument(span.clone()));
                let status = match tokio::time::timeout(timeout, &mut task).await {
                    Ok(Ok(status)) => status,
                    Ok(Err(join)) if join.is_panic() => Status::down("panicked"),
                    Ok(Err(_)) => Status::down("cancelled"),
                    Err(_) => {
                        task.abort();
                        Status::down(format!(
                            "timeout after {}",
                            humantime::format_duration(timeout)
                        ))
                    }
                };
                let duration = start.elapsed();
                span.record("status", status.as_str());
                span.record(
                    "duration_ms",
                    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
                );
                CheckResult {
                    name,
                    kind,
                    status,
                    duration,
                }
            }
        }))
        .await;
        Report::new(results, (self.0.now)())
    }
}
