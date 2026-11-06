//! Errors of the OAuth adapters and how they surface to callers.

use std::error::Error;

use mbr_auth_core::AuthError;

/// Why an adapter could not be built or could not complete a step.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OAuthError {
    /// The token endpoint could not be reached or answered 5xx.
    #[error("oauth token endpoint unavailable: {0}")]
    Exchange(#[source] Box<dyn Error + Send + Sync>),
    /// The token endpoint rejected the request; carries the provider's `error` code.
    #[error("oauth token request rejected: {0}")]
    Rejected(String),
    /// A profile endpoint (`/user`, `/users/@me`, …) could not be reached or answered 5xx.
    #[error("oauth profile endpoint unavailable: {0}")]
    Profile(#[source] Box<dyn Error + Send + Sync>),
    /// The account is outside the configured organisation or guild.
    #[error("account is not a member of the required organisation")]
    NotAMember,
    /// The configuration is invalid.
    #[error("oauth configuration invalid: {0}")]
    Config(String),
}

impl OAuthError {
    /// The stable error code: `upstream_unavailable`, `invalid_token`, `not_a_member` or
    /// `invalid_config`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Exchange(_) | Self::Profile(_) => "upstream_unavailable",
            Self::Rejected(_) => "invalid_token",
            Self::NotAMember => "not_a_member",
            Self::Config(_) => "invalid_config",
        }
    }

    pub(crate) fn exchange<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Exchange(Box::new(e))
    }

    pub(crate) fn profile<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Profile(Box::new(e))
    }
}

impl From<OAuthError> for AuthError {
    fn from(e: OAuthError) -> Self {
        match e {
            OAuthError::Exchange(src) | OAuthError::Profile(src) => Self::Upstream(src),
            OAuthError::Rejected(code) => Self::InvalidToken(code),
            OAuthError::NotAMember => Self::NotAMember,
            OAuthError::Config(m) => Self::Config(m),
        }
    }
}
