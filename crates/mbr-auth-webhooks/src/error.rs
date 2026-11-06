//! Why a delivery was refused.

use mbr_auth_core::StoreError;

/// Why a delivery was refused. Messages never include the body, the signature or a secret.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum WebhookError {
    /// The scheme's signature header is absent (401 `missing_signature`).
    #[error("missing signature header")]
    MissingSignature,
    /// The signature header is present but is not `sha256=<64 hex>` / `<64 hex>`
    /// (400 `malformed_signature`).
    #[error("malformed signature header")]
    MalformedSignature,
    /// Neither the current secret nor a still-valid previous one produced this signature
    /// (401 `signature_mismatch`).
    #[error("signature mismatch")]
    SignatureMismatch,
    /// The delivery id was already seen (202 `duplicate_delivery`: acknowledged, not processed).
    #[error("duplicate delivery")]
    Duplicate,
    /// The dedupe store failed.
    #[error("dedupe store failed")]
    Store(#[from] StoreError),
}

impl WebhookError {
    /// The stable machine-readable code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingSignature => "missing_signature",
            Self::MalformedSignature => "malformed_signature",
            Self::SignatureMismatch => "signature_mismatch",
            Self::Duplicate => "duplicate_delivery",
            Self::Store(_) => "internal",
        }
    }
}
