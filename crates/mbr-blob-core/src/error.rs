//! `BlobError` and URL scrubbing.

use std::borrow::Cow;

use url::Url;

/// A boxed error from a driver or user code.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;
/// `Result` with [`BlobError`].
pub type Result<T> = std::result::Result<T, BlobError>;

/// Classified object-storage failure.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BlobError {
    /// The object does not exist where one is required (`copy` source).
    #[error("blob not found")]
    NotFound,
    /// Create-only `put` (or write-once store) hit an existing key.
    #[error("blob already exists")]
    AlreadyExists,
    /// The key or prefix violates the `BlobKey` rules; rejected before any I/O.
    #[error("invalid blob key: {0}")]
    InvalidKey(String),
    /// The body exceeded the adapter's or ticket's size limit.
    #[error("blob too large (limit {limit} bytes)")]
    TooLarge {
        /// Limit that was exceeded.
        limit: u64,
    },
    /// The backend cannot be reached or asks for a retry.
    #[error("blob store unavailable: {0}")]
    Unavailable(Cow<'static, str>),
    /// The adapter does not implement this capability.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
    /// Misconfiguration; never contains credentials or a query string.
    #[error("blob store configuration: {0}")]
    Config(String),
    /// Anything else.
    #[error(transparent)]
    Other(#[from] BoxError),
}

impl BlobError {
    /// `true` only for [`BlobError::Unavailable`].
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    /// Stable code, also the `code` of the resulting `ApiError`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::AlreadyExists => "already_exists",
            Self::InvalidKey(_) => "invalid_key",
            Self::TooLarge { .. } => "too_large",
            Self::Unavailable(_) => "unavailable",
            Self::Unsupported(_) | Self::Config(_) | Self::Other(_) => "internal",
        }
    }

    /// Wrap any error as [`BlobError::Other`].
    pub fn other(e: impl Into<BoxError>) -> Self {
        Self::Other(e.into())
    }

    /// Shorthand for [`BlobError::Unavailable`].
    pub fn unavailable(why: impl Into<Cow<'static, str>>) -> Self {
        Self::Unavailable(why.into())
    }

    /// Shorthand for [`BlobError::InvalidKey`].
    pub fn invalid_key(why: impl Into<String>) -> Self {
        Self::InvalidKey(why.into())
    }
}

/// `<scheme>://<host>[:port]<path>`: a URL with its query string (signatures, tokens) removed.
#[must_use]
pub fn scrub_url(url: &Url) -> String {
    let mut out = format!("{}://", url.scheme());
    if let Some(host) = url.host_str() {
        out.push_str(host);
    }
    if let Some(port) = url.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }
    out.push_str(url.path());
    out
}

/// [`scrub_url`] for a string; anything that does not parse is cut at the first `?`.
#[must_use]
pub fn scrub_url_str(raw: &str) -> String {
    Url::parse(raw).map_or_else(
        |_| raw.split('?').next().unwrap_or_default().to_owned(),
        |u| scrub_url(&u),
    )
}

#[cfg(feature = "errors")]
impl From<BlobError> for mbr_errors::ApiError {
    fn from(e: BlobError) -> Self {
        use http::StatusCode;
        match &e {
            BlobError::NotFound => Self::not_found(e.code(), "not found"),
            BlobError::AlreadyExists => Self::conflict(e.code(), "already exists"),
            BlobError::InvalidKey(_) => Self::bad_request(e.code(), "invalid key"),
            BlobError::TooLarge { .. } => {
                Self::new(StatusCode::PAYLOAD_TOO_LARGE, e.code(), e.to_string())
            }
            BlobError::Unavailable(_) => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                e.code(),
                "storage unavailable",
            )
            .with_cause(e),
            BlobError::Unsupported(_) | BlobError::Config(_) | BlobError::Other(_) => {
                Self::internal(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_drops_query_and_fragment() {
        let u = Url::parse("https://s3.example:9000/bucket/k?X-Amz-Signature=abc#f").unwrap();
        assert_eq!(scrub_url(&u), "https://s3.example:9000/bucket/k");
        assert_eq!(scrub_url_str("not a url?X-Amz-Signature=abc"), "not a url");
    }

    #[test]
    fn codes_and_retryability() {
        assert!(BlobError::unavailable("io").is_retryable());
        assert!(!BlobError::NotFound.is_retryable());
        assert_eq!(BlobError::TooLarge { limit: 1 }.code(), "too_large");
        assert_eq!(BlobError::Unsupported("presign").code(), "internal");
    }

    #[cfg(feature = "errors")]
    #[test]
    fn api_error_mapping() {
        use http::StatusCode;
        use mbr_errors::ApiError;
        let rows = [
            (BlobError::NotFound, StatusCode::NOT_FOUND, "not_found"),
            (
                BlobError::AlreadyExists,
                StatusCode::CONFLICT,
                "already_exists",
            ),
            (
                BlobError::invalid_key("empty"),
                StatusCode::BAD_REQUEST,
                "invalid_key",
            ),
            (
                BlobError::TooLarge { limit: 10 },
                StatusCode::PAYLOAD_TOO_LARGE,
                "too_large",
            ),
            (
                BlobError::unavailable("x"),
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
            ),
            (
                BlobError::Config("x".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
            ),
            (
                BlobError::Unsupported("x"),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
            ),
            (
                BlobError::other(std::io::Error::other("x")),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
            ),
        ];
        for (e, status, code) in rows {
            let api = ApiError::from(e);
            assert_eq!(api.status(), status);
            assert_eq!(api.code(), code);
        }
    }
}
