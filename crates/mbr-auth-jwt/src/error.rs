//! Verification errors and their mapping onto `AuthError` / `ApiError`.

use std::error::Error;

use mbr_auth_core::AuthError;

/// Why a token was not accepted.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum JwtError {
    /// No bearer token on the request.
    #[error("missing bearer token")]
    Missing,
    /// The token failed verification; the message never echoes token contents.
    #[error("invalid token: {0}")]
    Invalid(&'static str),
    /// The token verified but lacks a required scope or audience.
    #[error("forbidden: {0}")]
    Forbidden(&'static str),
    /// The JWKS could not be fetched and no cached key applies.
    #[error("jwks unavailable")]
    JwksUnavailable(#[source] Box<dyn Error + Send + Sync>),
    /// Verifier misconfiguration.
    #[error("configuration error: {0}")]
    Config(String),
}

impl JwtError {
    /// A stable machine-readable code for problem responses.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Missing => "missing_token",
            Self::Invalid(_) => "invalid_token",
            Self::Forbidden(_) => "insufficient_scope",
            Self::JwksUnavailable(_) => "jwks_unavailable",
            Self::Config(_) => "config",
        }
    }

    /// Wrap a fetch or parse failure as [`JwtError::JwksUnavailable`].
    pub fn jwks_unavailable<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::JwksUnavailable(Box::new(e))
    }
}

impl From<JwtError> for AuthError {
    fn from(e: JwtError) -> Self {
        match e {
            JwtError::Missing => Self::Unauthenticated,
            JwtError::Invalid(m) => Self::InvalidToken(m.to_owned()),
            JwtError::Forbidden(_) => Self::InsufficientScope,
            JwtError::JwksUnavailable(src) => Self::Upstream(src),
            JwtError::Config(m) => Self::Config(m),
        }
    }
}
