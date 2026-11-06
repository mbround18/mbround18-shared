//! Prometheus text-format metrics with bounded label sets and no I/O.
//!
//! Every label value is declared up front, either as data ([`Counter::bounded`]) or as a type
//! ([`TypedCounter`] over a [`LabelValue`] enum), so a stray user-controlled string can never
//! create a new time series. Rendering is deterministic: families in registration order, series
//! in label order, one trailing newline.
//!
//! ```
//! use std::sync::Arc;
//! use mbr_metrics_text::{Buckets, Registry};
//!
//! # fn main() -> Result<(), mbr_metrics_text::MetricsError> {
//! let registry = Arc::new(Registry::new());
//! let requests = registry.counter(
//!     "http_requests_total",
//!     "HTTP requests",
//!     &[("method", &["GET", "POST"]), ("status", &["2xx", "4xx", "5xx"])],
//! )?;
//! requests.with(&["GET", "2xx"])?.inc();
//! assert!(requests.with(&["PUT", "2xx"]).is_err());
//!
//! let latency = registry.histogram(
//!     "http_request_duration_seconds",
//!     "Latency",
//!     &[("route", &["/"])],
//!     Buckets::latency(),
//! )?;
//! latency.with(&["/"])?.observe(0.012);
//! assert!(registry.render().starts_with("# HELP http_requests_total HTTP requests\n"));
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "axum")]
pub mod axum;
mod counter;
mod error;
mod gauge;
mod histogram;
mod label;
mod registry;
mod series;
mod text;

pub use counter::{Counter, CounterHandle, TypedCounter};
pub use error::{MetricsError, Result};
pub use gauge::{Gauge, GaugeF64, GaugeF64Handle, GaugeHandle, TypedGauge};
pub use histogram::{Buckets, Histogram, HistogramHandle, TypedHistogram};
pub use label::{Bounds, LabelNames, LabelValue};
pub use registry::{Collector, Family, Kind, Registry, Sample, SampleValue};
