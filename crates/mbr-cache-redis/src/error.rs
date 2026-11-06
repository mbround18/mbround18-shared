//! `CacheError` and its HTTP mapping.

use std::borrow::Cow;

/// Boxed error for the `Other` variant.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Convenience alias.
pub type Result<T, E = CacheError> = std::result::Result<T, E>;

/// Everything a [`crate::Cache`] can fail with. Messages never contain values, keys' ids or
/// connection URLs.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CacheError {
    /// Transport failure or timeout; retryable.
    #[error("cache unavailable: {0}")]
    Unavailable(Cow<'static, str>),
    /// Serialisation of a value failed, or a stored value did not deserialise (the key is
    /// deleted in that case).
    #[error("cache value serialisation failed")]
    Serde(#[source] serde_json::Error),
    /// `service`, `area`, `id` or `ttl` violated the key rules.
    #[error("invalid cache key: {0}")]
    InvalidKey(String),
    /// Adapter configuration (URL scheme, TLS policy, …).
    #[error("cache configuration: {0}")]
    Config(String),
    /// Anything else.
    #[error(transparent)]
    Other(#[from] BoxError),
}

impl CacheError {
    /// `true` when retrying later could succeed.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    /// Stable machine-readable code (also the `ApiError` code behind feature `errors`).
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "unavailable",
            Self::InvalidKey(_) => "invalid_key",
            Self::Serde(_) | Self::Config(_) | Self::Other(_) => "internal",
        }
    }

    /// Wrap any error as `Other`.
    pub fn other<E: std::error::Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Other(Box::new(e))
    }

    /// Build `Unavailable`.
    pub fn unavailable(why: impl Into<Cow<'static, str>>) -> Self {
        Self::Unavailable(why.into())
    }

    /// Build `InvalidKey`.
    pub fn invalid_key(why: impl Into<String>) -> Self {
        Self::InvalidKey(why.into())
    }
}

impl From<serde_json::Error> for CacheError {
    fn from(e: serde_json::Error) -> Self {
        Self::Serde(e)
    }
}

#[cfg(feature = "errors")]
impl From<CacheError> for mbr_errors::ApiError {
    fn from(e: CacheError) -> Self {
        use http::StatusCode;
        let code = e.code();
        match e {
            CacheError::Unavailable(_) => {
                Self::new(StatusCode::SERVICE_UNAVAILABLE, code, "cache unavailable").with_cause(e)
            }
            CacheError::InvalidKey(ref why) => Self::bad_request(code, why.clone()),
            CacheError::Serde(_) | CacheError::Config(_) | CacheError::Other(_) => {
                Self::internal(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_retry() {
        assert_eq!(CacheError::unavailable("x").code(), "unavailable");
        assert!(CacheError::unavailable("x").is_retryable());
        assert_eq!(CacheError::invalid_key("x").code(), "invalid_key");
        assert_eq!(CacheError::Config("x".into()).code(), "internal");
        assert!(!CacheError::Config("x".into()).is_retryable());
    }

    #[cfg(feature = "errors")]
    #[test]
    fn api_mapping() {
        use http::StatusCode;
        use mbr_errors::ApiError;
        let api: ApiError = CacheError::unavailable("down").into();
        assert_eq!(api.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(api.code(), "unavailable");
        let api: ApiError = CacheError::invalid_key("ttl must be > 0").into();
        assert_eq!(api.status(), StatusCode::BAD_REQUEST);
        let api: ApiError = CacheError::Config("c".into()).into();
        assert_eq!(api.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
