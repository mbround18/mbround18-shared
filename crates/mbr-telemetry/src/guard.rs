//! [`Guard`]: owns the SDK providers and flushes them on drop or `shutdown().await`.

#[cfg(feature = "otlp")]
use std::time::Duration;

/// How long each provider gets to flush at shutdown.
#[cfg(feature = "otlp")]
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(feature = "otlp")]
const SHUTDOWN_TARGET: &str = "mbr_telemetry::shutdown";

/// The SDK providers behind an exporting `Guard`.
#[cfg(feature = "otlp")]
#[derive(Debug, Default)]
pub(crate) struct Providers {
    pub(crate) tracer: Option<opentelemetry_sdk::trace::SdkTracerProvider>,
    pub(crate) meter: Option<opentelemetry_sdk::metrics::SdkMeterProvider>,
    pub(crate) logger: Option<opentelemetry_sdk::logs::SdkLoggerProvider>,
}

#[cfg(feature = "otlp")]
impl Providers {
    /// Flush and stop every provider, giving each up to `timeout`. Failures are logged, not
    /// returned: shutdown has no caller left to act on them.
    pub(crate) fn shutdown_with_timeout(&self, timeout: Duration) {
        if let Some(p) = &self.tracer
            && let Err(e) = p.shutdown_with_timeout(timeout)
        {
            tracing::warn!(target: SHUTDOWN_TARGET, signal = "traces", error = %e, "shutdown reported an error");
        }
        if let Some(p) = &self.logger
            && let Err(e) = p.shutdown_with_timeout(timeout)
        {
            tracing::warn!(target: SHUTDOWN_TARGET, signal = "logs", error = %e, "shutdown reported an error");
        }
        if let Some(p) = &self.meter
            && let Err(e) = p.shutdown_with_timeout(timeout)
        {
            tracing::warn!(target: SHUTDOWN_TARGET, signal = "metrics", error = %e, "shutdown reported an error");
        }
    }

    /// Push pending data without stopping.
    pub(crate) fn force_flush(&self) {
        if let Some(p) = &self.tracer
            && let Err(e) = p.force_flush()
        {
            tracing::debug!(target: SHUTDOWN_TARGET, signal = "traces", error = %e, "force_flush reported an error");
        }
        if let Some(p) = &self.logger
            && let Err(e) = p.force_flush()
        {
            tracing::debug!(target: SHUTDOWN_TARGET, signal = "logs", error = %e, "force_flush reported an error");
        }
        if let Some(p) = &self.meter
            && let Err(e) = p.force_flush()
        {
            tracing::debug!(target: SHUTDOWN_TARGET, signal = "metrics", error = %e, "force_flush reported an error");
        }
    }

    /// Register the meter (and tracer) providers globally so `global::meter(..)` works.
    pub(crate) fn set_global(&self) {
        if let Some(meter) = &self.meter {
            opentelemetry::global::set_meter_provider(meter.clone());
        }
        if let Some(tracer) = &self.tracer {
            opentelemetry::global::set_tracer_provider(tracer.clone());
        }
    }
}

/// Keeps telemetry alive; dropping it flushes pending spans and logs (research R3).
///
/// On a multi-thread runtime the drop blocks in place for up to five seconds per signal. On a
/// current-thread runtime or outside tokio it logs a warning instead, because blocking there
/// would hang the process. Call [`Guard::shutdown`] for a flush that works everywhere.
#[must_use = "dropping the Guard flushes telemetry; bind it to `_guard`"]
#[derive(Debug)]
pub struct Guard {
    #[cfg(feature = "otlp")]
    pub(crate) providers: Option<Providers>,
    pub(crate) flushed: bool,
    /// Scoped subscriber for `testing::in_memory`; dropped with the guard.
    #[allow(dead_code)]
    pub(crate) scoped: Option<tracing::subscriber::DefaultGuard>,
    pub(crate) exporting: bool,
}

impl Guard {
    /// A guard that does nothing: returned by a second `init`, and useful in tests.
    pub const fn noop() -> Self {
        Self {
            #[cfg(feature = "otlp")]
            providers: None,
            flushed: true,
            scoped: None,
            exporting: false,
        }
    }

    pub(crate) const fn console_only() -> Self {
        Self {
            #[cfg(feature = "otlp")]
            providers: None,
            flushed: false,
            scoped: None,
            exporting: false,
        }
    }

    #[cfg(feature = "otlp")]
    pub(crate) const fn with_providers(providers: Providers) -> Self {
        Self {
            providers: Some(providers),
            flushed: false,
            scoped: None,
            exporting: true,
        }
    }

    /// Whether this guard owns exporters.
    #[must_use]
    pub const fn exporting(&self) -> bool {
        self.exporting
    }

    /// Flush and stop exporting. Runs on a blocking thread so it is safe on any runtime flavour;
    /// afterwards `Drop` does nothing.
    #[cfg_attr(not(feature = "otlp"), allow(clippy::unused_async))]
    pub async fn shutdown(mut self) {
        self.flushed = true;
        #[cfg(feature = "otlp")]
        if let Some(providers) = self.providers.take() {
            let join = tokio::task::spawn_blocking(move || {
                providers.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
            });
            if let Err(e) = join.await {
                tracing::warn!(target: SHUTDOWN_TARGET, error = %e, "shutdown task failed");
            }
        }
    }

    /// Push pending spans, logs and metrics now without stopping. Best effort.
    #[cfg_attr(not(feature = "otlp"), allow(clippy::missing_const_for_fn))]
    pub fn force_flush(&self) {
        #[cfg(feature = "otlp")]
        if let Some(providers) = &self.providers {
            providers.force_flush();
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        #[cfg(feature = "otlp")]
        if let Some(providers) = self.providers.take() {
            match tokio::runtime::Handle::try_current() {
                Ok(handle)
                    if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
                {
                    tokio::task::block_in_place(|| {
                        providers.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
                    });
                }
                _ => {
                    tracing::warn!(
                        target: SHUTDOWN_TARGET,
                        "cannot flush telemetry synchronously here; call Guard::shutdown().await before exit"
                    );
                }
            }
        }
    }
}
