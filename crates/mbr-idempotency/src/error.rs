//! [`IdempotencyError`] and the problem codes the layer answers with.

/// Errors from keys, bodies and stores.
///
/// The layer maps them to problem responses: [`InvalidKey`](Self::InvalidKey) → 400
/// [`codes::KEY_INVALID`], [`BodyTooLarge`](Self::BodyTooLarge) → 413
/// [`codes::BODY_TOO_LARGE`], every store failure → 503 [`codes::STORE_UNAVAILABLE`].
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum IdempotencyError {
    /// The `Idempotency-Key` is not 1–255 bytes of visible ASCII (`0x21..=0x7E`).
    #[error("idempotency key must be 1-255 bytes of visible ASCII")]
    InvalidKey,
    /// The request body is larger than the layer's `max_body`.
    #[error("request body exceeds the idempotency limit")]
    BodyTooLarge,
    /// A store failed for a reason that is not a database error.
    #[error("idempotency store: {0}")]
    Store(String),
    /// The Postgres store failed (feature `postgres`).
    #[cfg(feature = "postgres")]
    #[error("idempotency database: {0}")]
    Database(#[from] sqlx::Error),
    /// [`idempotent_insert`](crate::idempotent_insert) was given an invalid table, column or
    /// conflict list (feature `postgres`).
    #[cfg(feature = "postgres")]
    #[error("idempotent_insert: {0}")]
    InvalidInsert(String),
}

/// Crate-wide result alias.
pub type Result<T, E = IdempotencyError> = std::result::Result<T, E>;

/// Problem `code`s returned by [`IdempotencyLayer`](crate::IdempotencyLayer).
pub mod codes {
    /// 400: an unsafe request without `Idempotency-Key` while `require(true)`.
    pub const KEY_REQUIRED: &str = "idempotency-key-required";
    /// 400: the key is empty, longer than 255 bytes or not visible ASCII.
    pub const KEY_INVALID: &str = "idempotency-key-invalid";
    /// 413: the request body is larger than `max_body`.
    pub const BODY_TOO_LARGE: &str = "idempotency-body-too-large";
    /// 400: the request body could not be read (the client went away mid-body).
    pub const BODY_UNREADABLE: &str = "idempotency-body-unreadable";
    /// 409 with `Retry-After: 1`: the same request is still being processed.
    pub const IN_PROGRESS: &str = "idempotency-in-progress";
    /// 422: the key was already used for a different request.
    pub const KEY_REUSED: &str = "idempotency-key-reused";
    /// 503: the store could not be reached; the handler did not run, so retrying is safe.
    pub const STORE_UNAVAILABLE: &str = "idempotency-store-unavailable";
}
