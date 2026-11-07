//! [`UploadMetrics`]: `upload_bytes_total` on an `mbr-metrics-text` registry.

use std::sync::Arc;

use mbr_metrics_text::{Counter, MetricsError, Registry};

/// Counter name: bytes of accepted (newly staged) chunks.
pub const UPLOAD_BYTES_TOTAL: &str = "upload_bytes_total";

/// The upload metrics (FR-061). Register once per registry and pass to
/// [`UploadsBuilder::metrics`](crate::UploadsBuilder::metrics).
#[derive(Clone, Debug)]
pub struct UploadMetrics {
    bytes: Arc<Counter>,
}

impl UploadMetrics {
    /// Register `upload_bytes_total` (counter, no labels) on `registry`. Bridge the registry to
    /// OpenTelemetry with `mbr-telemetry`'s `TextMetricsBridge`.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] when the family is already registered there.
    pub fn register(registry: &Registry) -> Result<Self, MetricsError> {
        Ok(Self {
            bytes: registry.counter(
                UPLOAD_BYTES_TOTAL,
                "Bytes of upload chunks accepted and staged (duplicates are not counted).",
                &[],
            )?,
        })
    }

    pub(crate) fn accepted(&self, bytes: u64) {
        self.bytes.add(bytes);
    }
}
