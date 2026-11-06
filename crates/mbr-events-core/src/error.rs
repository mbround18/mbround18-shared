//! `EventsError`, `HandlerError` and the crate `Result`.

use std::time::Duration;

/// Any boxed error.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Crate result type.
pub type Result<T, E = EventsError> = std::result::Result<T, E>;

/// Every failure a bus, consumer or outbox can report.
///
/// Messages never contain connection URLs, credentials or payloads.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EventsError {
    /// The envelope could not be encoded.
    #[error("serialize: {0}")]
    Serialize(#[source] serde_json::Error),
    /// The body could not be decoded as an envelope of the expected type.
    #[error("deserialize: {0}")]
    Deserialize(#[source] serde_json::Error),
    /// The broker is not reachable or has no responders; retryable.
    #[error("unavailable: {0}")]
    Unavailable(String),
    /// The broker did not answer in time; retryable.
    #[error("timeout after {0:?}")]
    Timeout(Duration),
    /// A stream exists with a setting that cannot be reconciled in place.
    #[error("stream {name} conflict on {field}")]
    StreamConflict {
        /// Stream name.
        name: String,
        /// The field that differs.
        field: &'static str,
    },
    /// Invalid or conflicting configuration.
    #[error("config: {0}")]
    Config(String),
    /// A subject or filter failed validation.
    #[error("invalid subject: {0}")]
    Subject(String),
    /// Anything else.
    #[error(transparent)]
    Other(#[from] BoxError),
}

impl EventsError {
    /// Wrap any error as [`EventsError::Other`].
    pub fn other(e: impl Into<BoxError>) -> Self {
        Self::Other(e.into())
    }

    /// Build [`EventsError::Unavailable`].
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable(reason.into())
    }

    /// Build [`EventsError::Config`].
    pub fn config(reason: impl Into<String>) -> Self {
        Self::Config(reason.into())
    }

    /// `true` for transient broker failures worth retrying.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::Timeout(_))
    }

    /// Stable snake-case code for logs and metrics labels.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Serialize(_) => "serialize",
            Self::Deserialize(_) => "deserialize",
            Self::Unavailable(_) => "unavailable",
            Self::Timeout(_) => "timeout",
            Self::StreamConflict { .. } => "stream_conflict",
            Self::Config(_) => "config",
            Self::Subject(_) => "subject",
            Self::Other(_) => "other",
        }
    }
}

/// What a handler reports when it cannot process a message.
#[derive(Debug, thiserror::Error)]
pub enum HandlerError {
    /// Transient failure: redeliver after the configured backoff.
    #[error("retry: {0}")]
    Retry(#[source] BoxError),
    /// The message can never be processed: dead-letter and stop.
    #[error("permanent: {0}")]
    Permanent(#[source] BoxError),
}

impl HandlerError {
    /// Build [`HandlerError::Retry`].
    pub fn retry(e: impl Into<BoxError>) -> Self {
        Self::Retry(e.into())
    }

    /// Build [`HandlerError::Permanent`].
    pub fn permanent(e: impl Into<BoxError>) -> Self {
        Self::Permanent(e.into())
    }

    /// `true` for [`HandlerError::Retry`].
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Retry(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_strings() {
        assert_eq!(
            EventsError::unavailable("no responders").to_string(),
            "unavailable: no responders"
        );
        assert_eq!(
            EventsError::Timeout(Duration::from_secs(5)).to_string(),
            "timeout after 5s"
        );
        assert_eq!(
            EventsError::StreamConflict {
                name: "ORDERS".into(),
                field: "storage"
            }
            .to_string(),
            "stream ORDERS conflict on storage"
        );
        assert_eq!(EventsError::config("x").to_string(), "config: x");
        assert_eq!(
            EventsError::Subject("a..b".into()).to_string(),
            "invalid subject: a..b"
        );
        assert_eq!(
            EventsError::other("already acked").to_string(),
            "already acked"
        );
        assert_eq!(HandlerError::retry("db down").to_string(), "retry: db down");
        assert_eq!(
            HandlerError::permanent("bad schema").to_string(),
            "permanent: bad schema"
        );
    }

    #[test]
    fn codes_and_retryability() {
        assert!(EventsError::unavailable("x").is_retryable());
        assert!(EventsError::Timeout(Duration::ZERO).is_retryable());
        assert!(!EventsError::config("x").is_retryable());
        assert_eq!(EventsError::other("x").code(), "other");
        assert_eq!(EventsError::Subject("x".into()).code(), "subject");
        assert!(HandlerError::retry("x").is_retryable());
        assert!(!HandlerError::permanent("x").is_retryable());
    }
}
