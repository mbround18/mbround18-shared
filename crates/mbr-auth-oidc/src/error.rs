//! Errors of the OIDC adapter and how they surface to callers.

use std::error::Error;

use mbr_auth_core::AuthError;
use mbr_auth_jwt::JwtError;

/// Why the adapter could not be built or could not complete a step.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OidcError {
    /// Discovery failed: transport, non-2xx, unparsable document or issuer mismatch.
    #[error("oidc discovery failed: {0}")]
    Discovery(#[source] Box<dyn Error + Send + Sync>),
    /// The token endpoint could not be reached or answered 5xx.
    #[error("oidc token endpoint unavailable: {0}")]
    Exchange(#[source] Box<dyn Error + Send + Sync>),
    /// The token endpoint rejected the request (4xx); carries the `error` field.
    #[error("oidc token request rejected: {0}")]
    Rejected(String),
    /// The ID token failed verification.
    #[error(transparent)]
    Verify(#[from] JwtError),
    /// The configuration is invalid.
    #[error("oidc configuration invalid: {0}")]
    Config(String),
}

impl OidcError {
    /// The stable error code: `upstream_unavailable`, `invalid_token` or `invalid_config`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Discovery(_) | Self::Exchange(_) | Self::Verify(JwtError::JwksUnavailable(_)) => {
                "upstream_unavailable"
            }
            Self::Rejected(_) | Self::Verify(_) => "invalid_token",
            Self::Config(_) => "invalid_config",
        }
    }

    pub(crate) fn discovery<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Discovery(Box::new(e))
    }

    pub(crate) fn exchange<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Exchange(Box::new(e))
    }
}

impl From<OidcError> for AuthError {
    fn from(e: OidcError) -> Self {
        match e {
            OidcError::Discovery(src) | OidcError::Exchange(src) => Self::Upstream(src),
            OidcError::Rejected(code) => Self::InvalidToken(code),
            OidcError::Verify(jwt) => jwt.into(),
            OidcError::Config(m) => Self::Config(m),
        }
    }
}
