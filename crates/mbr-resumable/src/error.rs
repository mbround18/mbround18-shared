//! [`ResumableError`] and the problem codes the router answers with.

/// Errors from [`Uploads`](crate::Uploads) and [`Store`](crate::Store) adapters.
///
/// With feature `axum` the router maps them to `application/problem+json`:
/// [`BadRequest`](Self::BadRequest) → 400 [`codes::INVALID`], [`NotFound`](Self::NotFound) →
/// 404 [`codes::NOT_FOUND`], [`Store`](Self::Store) → 502 [`codes::STORE`] and
/// [`Io`](Self::Io) → 500 [`codes::INTERNAL`].
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum ResumableError {
    /// The request is invalid; the message is safe to show to the client.
    #[error("{0}")]
    BadRequest(String),
    /// No upload with that id (or the id is not 24 lowercase hex characters).
    #[error("no such upload")]
    NotFound,
    /// The store behind [`Store`](crate::Store) failed.
    #[error("store: {0}")]
    Store(String),
    /// Staging on local disk failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl ResumableError {
    /// A [`BadRequest`](Self::BadRequest).
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    /// A [`Store`](Self::Store) error from any displayable cause.
    pub fn store(cause: impl std::fmt::Display) -> Self {
        Self::Store(cause.to_string())
    }

    /// Short name for span `outcome` fields.
    pub(crate) const fn outcome(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::NotFound => "not_found",
            Self::Store(_) => "store_error",
            Self::Io(_) => "io_error",
        }
    }
}

/// Crate-wide result alias.
pub type Result<T, E = ResumableError> = std::result::Result<T, E>;

/// Problem `code`s returned by the router (feature `axum`).
pub mod codes {
    /// 400: invalid name, scope, size, chunk, `x-crc32` or missing chunks on `complete`.
    pub const INVALID: &str = "upload-invalid";
    /// 404: no such upload.
    pub const NOT_FOUND: &str = "upload-not-found";
    /// 413: the chunk body is larger than the upload's chunk size plus 64 KiB.
    pub const TOO_LARGE: &str = "upload-chunk-too-large";
    /// 502: the store could not be reached.
    pub const STORE: &str = "upload-store-unavailable";
    /// 500: staging on local disk failed.
    pub const INTERNAL: &str = "upload-internal";
}
