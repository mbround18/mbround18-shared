//! Failures: configuration, key handling, GitHub's answer and the transport to it.

use mbr_auth_jwt::JwtError;
use mbr_config::ConfigError;

/// What can go wrong minting an app JWT or an installation token.
///
/// `Display` never carries a key, a token or a response body.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GitHubAppError {
    /// The private key is not an RSA PEM, or signing failed.
    #[error("github app key: {0}")]
    Key(#[source] JwtError),
    /// GitHub answered with a non-success status that describes the request (404 for an owner
    /// without an installation, 422 for a bad body). 401 and 5xx are [`Self::Upstream`].
    #[error("github api responded {status}")]
    Api {
        /// The HTTP status.
        status: u16,
    },
    /// GitHub was unreachable, answered 5xx, rejected the app JWT (401) or sent an unreadable
    /// body. Retry later; the cached token (if any) was not touched.
    #[error("github unavailable: {0}")]
    Upstream(#[source] Box<dyn std::error::Error + Send + Sync + 'static>),
    /// Environment or construction problem; message names the variable, never its value.
    #[error("github app configuration: {0}")]
    Config(String),
}

impl GitHubAppError {
    /// The stable error code: `invalid_config`, `upstream_rejected`, `upstream_unavailable`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Key(_) | Self::Config(_) => "invalid_config",
            Self::Api { .. } => "upstream_rejected",
            Self::Upstream(_) => "upstream_unavailable",
        }
    }

    pub(crate) fn upstream(e: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Upstream(Box::new(e))
    }
}

impl From<ConfigError> for GitHubAppError {
    fn from(e: ConfigError) -> Self {
        Self::Config(e.to_string())
    }
}

impl From<JwtError> for GitHubAppError {
    fn from(e: JwtError) -> Self {
        Self::Key(e)
    }
}
