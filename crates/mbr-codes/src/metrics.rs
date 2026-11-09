//! [`CodeMetrics`]: `code_reads_total{format}` on an `mbr-metrics-text` registry.

use std::sync::Arc;

use mbr_metrics_text::{Counter, MetricsError, Registry};

use crate::{Format, Reading};

/// Counter name: codes read, by format.
pub const READS_TOTAL: &str = "code_reads_total";

const FORMATS: &[&str] = &["sema2026", "vcard", "mecard", "url", "unknown"];

/// Read counts by [`Format`]. Register once per registry.
#[derive(Clone, Debug)]
pub struct CodeMetrics {
    reads: Arc<Counter>,
}

impl CodeMetrics {
    /// Register `code_reads_total{format}` on `registry`.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] when the family is already registered there.
    pub fn register(registry: &Registry) -> Result<Self, MetricsError> {
        Ok(Self {
            reads: registry.counter(
                READS_TOTAL,
                "Codes read, by recognised format.",
                &[("format", FORMATS)],
            )?,
        })
    }

    /// Count one reading.
    pub fn observe(&self, reading: &Reading) {
        self.count(reading.format);
    }

    /// Count one read of `format`.
    pub fn count(&self, format: Format) {
        if let Ok(h) = self.reads.with(&[format.as_str()]) {
            h.inc();
        }
    }
}
