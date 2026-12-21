//! [`AuthzError`]: every failure, with a stable code and the OAuth error it maps to.

use mbr_auth_core::StoreError;

/// Everything that can go wrong. Variants never carry a token, code, verifier or other input
/// a caller sent; the `&'static str` details are fixed descriptions.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthzError {
    /// A required parameter is missing, repeated or malformed.
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
    /// The client is unknown, or its metadata document can't be used.
    #[error("invalid client: {0}")]
    InvalidClient(&'static str),
    /// A code or refresh token is unknown, expired, used, or doesn't match the request.
    #[error("invalid grant: {0}")]
    InvalidGrant(&'static str),
    /// The client may not use this grant type.
    #[error("unauthorized client")]
    UnauthorizedClient,
    /// Not `authorization_code` or `refresh_token`.
    #[error("unsupported grant type")]
    UnsupportedGrantType,
    /// A requested scope isn't declared, or a refresh asked for more than the grant holds.
    #[error("invalid scope: {0}")]
    InvalidScope(&'static str),
    /// The `resource` isn't one this server issues tokens for (RFC 8707).
    #[error("invalid target")]
    InvalidTarget,
    /// The person declined.
    #[error("access denied")]
    AccessDenied,
    /// A redirect address is not allowed or not registered.
    #[error("invalid redirect uri: {0}")]
    InvalidRedirectUri(&'static str),
    /// Registration metadata is unusable (RFC 7591).
    #[error("invalid client metadata: {0}")]
    InvalidClientMetadata(&'static str),
    /// The access token is missing, unknown, expired, revoked or for another resource.
    #[error("invalid token")]
    InvalidToken,
    /// The grant lacks scopes this needs. Holds the declared scope IDs that are missing.
    #[error("insufficient scope")]
    InsufficientScope {
        /// The scopes missing from the grant.
        missing: Vec<String>,
    },
    /// The server or a mount was configured wrongly. Built at start-up, never from a request.
    #[error("configuration: {0}")]
    Config(String),
    /// The store failed.
    #[error("store: {0}")]
    Store(#[from] StoreError),
    /// A client metadata document could not be fetched or used.
    #[error("client metadata fetch: {0}")]
    Fetch(&'static str),
}

/// `Result` with [`AuthzError`].
pub type Result<T, E = AuthzError> = std::result::Result<T, E>;

impl AuthzError {
    /// The stable code: the OAuth error name where there is one.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::InvalidClient(_) => "invalid_client",
            Self::InvalidGrant(_) => "invalid_grant",
            Self::UnauthorizedClient => "unauthorized_client",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::InvalidScope(_) => "invalid_scope",
            Self::InvalidTarget => "invalid_target",
            Self::AccessDenied => "access_denied",
            Self::InvalidRedirectUri(_) => "invalid_redirect_uri",
            Self::InvalidClientMetadata(_) => "invalid_client_metadata",
            Self::InvalidToken => "invalid_token",
            Self::InsufficientScope { .. } => "insufficient_scope",
            Self::Config(_) => "config",
            Self::Store(_) => "store",
            Self::Fetch(_) => "fetch",
        }
    }

    /// The HTTP status for this error on the token, registration and revocation endpoints.
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::InvalidClient(_) | Self::InvalidToken => 401,
            Self::InsufficientScope { .. } => 403,
            Self::Store(_) | Self::Config(_) => 500,
            _ => 400,
        }
    }

    /// The OAuth error body: `{"error": code, "error_description": text}`. Server-side
    /// failures get a generic description so nothing internal leaks.
    #[must_use]
    pub fn body(&self) -> serde_json::Value {
        let (code, description) = match self {
            Self::Store(_) | Self::Config(_) => (
                "server_error",
                "the server could not complete the request".to_owned(),
            ),
            Self::Fetch(_) => ("invalid_client", self.to_string()),
            other => (other.code(), other.to_string()),
        };
        serde_json::json!({ "error": code, "error_description": description })
    }
}

#[cfg(test)]
mod tests {
    use super::AuthzError;

    #[test]
    fn codes_are_stable() {
        let cases = [
            (AuthzError::InvalidRequest("x"), "invalid_request", 400),
            (AuthzError::InvalidClient("x"), "invalid_client", 401),
            (AuthzError::InvalidGrant("x"), "invalid_grant", 400),
            (AuthzError::UnauthorizedClient, "unauthorized_client", 400),
            (
                AuthzError::UnsupportedGrantType,
                "unsupported_grant_type",
                400,
            ),
            (AuthzError::InvalidScope("x"), "invalid_scope", 400),
            (AuthzError::InvalidTarget, "invalid_target", 400),
            (AuthzError::AccessDenied, "access_denied", 400),
            (
                AuthzError::InvalidRedirectUri("x"),
                "invalid_redirect_uri",
                400,
            ),
            (
                AuthzError::InvalidClientMetadata("x"),
                "invalid_client_metadata",
                400,
            ),
            (AuthzError::InvalidToken, "invalid_token", 401),
            (
                AuthzError::InsufficientScope { missing: vec![] },
                "insufficient_scope",
                403,
            ),
            (AuthzError::Config("x".into()), "config", 500),
            (AuthzError::Fetch("x"), "fetch", 400),
        ];
        for (error, code, status) in cases {
            assert_eq!(error.code(), code);
            assert_eq!(error.status(), status, "{code}");
        }
    }

    #[test]
    fn server_errors_hide_details() {
        let body = AuthzError::Config("secret path /etc/x".into()).body();
        assert_eq!(body["error"], "server_error");
        assert!(!body.to_string().contains("/etc/x"));
    }
}
