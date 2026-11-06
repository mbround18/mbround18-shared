//! `StoreError`: the one error type adapters classify driver errors into.

use std::borrow::Cow;
use std::fmt;

use http::StatusCode;
use mbr_errors::ApiError;

/// A boxed error from a driver or user code.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;
/// `Result` with [`StoreError`].
pub type Result<T> = std::result::Result<T, StoreError>;

/// Classified storage failure. The mapping to HTTP lives in
/// `specs/007-storage/contracts/error-classification.md`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A uniqueness or exclusion constraint rejected the write (409 `conflict`).
    Conflict {
        /// Constraint name when the driver reports one; kept for logs, never sent to clients.
        constraint: Option<String>,
    },
    /// The row does not exist (404 `not_found`).
    NotFound,
    /// The store cannot be reached or asks for a retry (503 `unavailable`, retryable).
    Unavailable(Cow<'static, str>),
    /// A paging cursor could not be decoded (400 `invalid_cursor`).
    InvalidCursor,
    /// An applied migration no longer matches the source (500 `internal`).
    MigrationDrift {
        /// Version of the first migration whose checksum differs.
        version: i64,
    },
    /// Misconfiguration detected at connect time (500 `internal`). Never contains a URL.
    Config(String),
    /// Anything else (500 `internal`).
    Other(#[from] BoxError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict {
                constraint: Some(c),
            } => write!(f, "conflict on {c}"),
            Self::Conflict { constraint: None } => f.write_str("conflict"),
            Self::NotFound => f.write_str("not found"),
            Self::Unavailable(why) => write!(f, "store unavailable: {why}"),
            Self::InvalidCursor => f.write_str("invalid cursor"),
            Self::MigrationDrift { version } => {
                write!(f, "migration drift at version {version}")
            }
            Self::Config(msg) => write!(f, "store configuration: {msg}"),
            Self::Other(e) => fmt::Display::fmt(e, f),
        }
    }
}

impl StoreError {
    /// Stable machine-readable code, also the `code` of the resulting [`ApiError`].
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Conflict { .. } => "conflict",
            Self::NotFound => "not_found",
            Self::Unavailable(_) => "unavailable",
            Self::InvalidCursor => "invalid_cursor",
            Self::MigrationDrift { .. } | Self::Config(_) | Self::Other(_) => "internal",
        }
    }

    /// `true` only for [`StoreError::Unavailable`]: the same call may succeed shortly.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    /// Wrap any error as [`StoreError::Other`].
    pub fn other(e: impl Into<BoxError>) -> Self {
        Self::Other(e.into())
    }

    /// Shorthand for [`StoreError::Unavailable`].
    pub fn unavailable(why: impl Into<Cow<'static, str>>) -> Self {
        Self::Unavailable(why.into())
    }

    /// Shorthand for [`StoreError::Conflict`] with a constraint name.
    pub fn conflict(constraint: impl Into<String>) -> Self {
        Self::Conflict {
            constraint: Some(constraint.into()),
        }
    }

    const fn status(&self) -> StatusCode {
        match self {
            Self::Conflict { .. } => StatusCode::CONFLICT,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::InvalidCursor => StatusCode::BAD_REQUEST,
            Self::MigrationDrift { .. } | Self::Config(_) | Self::Other(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }
}

impl From<StoreError> for ApiError {
    /// 4xx/503 keep their fixed message (the constraint name stays in logs); 500s go through
    /// `ApiError::internal` so the cause is logged once and hidden.
    fn from(e: StoreError) -> Self {
        match &e {
            StoreError::Conflict { .. } => Self::conflict(e.code(), "conflict"),
            StoreError::NotFound => Self::not_found(e.code(), "not found"),
            StoreError::Unavailable(_) => {
                Self::new(e.status(), e.code(), "store unavailable").with_cause(e)
            }
            StoreError::InvalidCursor => Self::bad_request(e.code(), "invalid cursor"),
            StoreError::MigrationDrift { .. } | StoreError::Config(_) | StoreError::Other(_) => {
                Self::internal(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variants() -> Vec<(StoreError, StatusCode, &'static str, bool)> {
        vec![
            (
                StoreError::conflict("users_email_key"),
                StatusCode::CONFLICT,
                "conflict",
                false,
            ),
            (
                StoreError::Conflict { constraint: None },
                StatusCode::CONFLICT,
                "conflict",
                false,
            ),
            (
                StoreError::NotFound,
                StatusCode::NOT_FOUND,
                "not_found",
                false,
            ),
            (
                StoreError::unavailable("pool_timeout"),
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                true,
            ),
            (
                StoreError::InvalidCursor,
                StatusCode::BAD_REQUEST,
                "invalid_cursor",
                false,
            ),
            (
                StoreError::MigrationDrift { version: 3 },
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                false,
            ),
            (
                StoreError::Config("SET ROLE app failed: 42704".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                false,
            ),
            (
                StoreError::other(std::io::Error::other("boom")),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                false,
            ),
        ]
    }

    #[test]
    fn every_variant_maps_to_its_status_and_code() {
        for (err, status, code, retryable) in variants() {
            assert_eq!(err.code(), code, "{err}");
            assert_eq!(err.is_retryable(), retryable, "{err}");
            let api = ApiError::from(err);
            assert_eq!(api.status(), status);
            assert_eq!(api.code(), code);
        }
    }

    #[test]
    fn conflict_constraint_is_in_display_but_not_in_response() {
        let err = StoreError::conflict("users_email_key");
        assert_eq!(err.to_string(), "conflict on users_email_key");
        let api = ApiError::from(err);
        assert!(!format!("{api:?}").contains("users_email_key"));
    }

    #[test]
    fn display_is_stable() {
        assert_eq!(StoreError::NotFound.to_string(), "not found");
        assert_eq!(
            StoreError::unavailable("io").to_string(),
            "store unavailable: io"
        );
        assert_eq!(
            StoreError::MigrationDrift { version: 7 }.to_string(),
            "migration drift at version 7"
        );
        assert_eq!(
            StoreError::Config("x".into()).to_string(),
            "store configuration: x"
        );
    }
}
