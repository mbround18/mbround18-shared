//! [`MetricsError`]: every way a registry call can be refused.

/// Why a metric could not be created, registered or addressed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MetricsError {
    /// `with()` was given a value that the metric did not declare.
    #[error("label value {value:?} is not declared for label {label} of metric {metric}")]
    UnknownLabel {
        /// Metric name.
        metric: &'static str,
        /// Label name.
        label: &'static str,
        /// The rejected value.
        value: String,
    },
    /// `with()` was given the wrong number of values.
    #[error("metric {metric} expects {expected} label values, got {got}")]
    LabelArity {
        /// Metric name.
        metric: &'static str,
        /// Declared label count.
        expected: usize,
        /// Values supplied.
        got: usize,
    },
    /// A collector with this name is already registered.
    #[error("metric {name} is already registered")]
    DuplicateName {
        /// Metric name.
        name: &'static str,
    },
    /// A metric or label name is not `[a-zA-Z_:][a-zA-Z0-9_:]*` (labels: and not `__`-prefixed).
    #[error("invalid metric or label name {name:?}")]
    InvalidName {
        /// The offending name.
        name: String,
    },
    /// Histogram bounds were empty, non-finite or not strictly increasing.
    #[error("histogram buckets must be finite, strictly increasing and non-empty")]
    InvalidBuckets,
}

impl MetricsError {
    /// A stable snake-case code for logs and tests.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownLabel { .. } => "unknown_label",
            Self::LabelArity { .. } => "label_arity",
            Self::DuplicateName { .. } => "duplicate_name",
            Self::InvalidName { .. } => "invalid_name",
            Self::InvalidBuckets => "invalid_buckets",
        }
    }
}

/// `Result` with [`MetricsError`] as the default error.
pub type Result<T, E = MetricsError> = core::result::Result<T, E>;
