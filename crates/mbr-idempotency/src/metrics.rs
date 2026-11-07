//! [`IdempotencyMetrics`]: `idempotent_replay_total` on an `mbr-metrics-text` registry.

use std::sync::Arc;

use mbr_metrics_text::{Counter, MetricsError, Registry};

/// Counter name: responses served from the store instead of the handler.
pub const REPLAY_TOTAL: &str = "idempotent_replay_total";

/// The layer's metrics. Register once per registry and pass to
/// [`IdempotencyLayer::metrics`](crate::IdempotencyLayer::metrics).
#[derive(Clone, Debug)]
pub struct IdempotencyMetrics {
    replays: Arc<Counter>,
}

impl IdempotencyMetrics {
    /// Register `idempotent_replay_total` (counter, no labels) on `registry`. Bridge the
    /// registry to OpenTelemetry with `mbr-telemetry`'s `TextMetricsBridge`.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] when the family is already registered there.
    pub fn register(registry: &Registry) -> Result<Self, MetricsError> {
        Ok(Self {
            replays: registry.counter(
                REPLAY_TOTAL,
                "Responses replayed from the idempotency store instead of running the handler.",
                &[],
            )?,
        })
    }

    pub(crate) fn replayed(&self) {
        self.replays.inc();
    }
}
