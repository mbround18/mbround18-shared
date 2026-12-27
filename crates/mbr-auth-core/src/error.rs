//! Error types shared by every `mbr-auth-*` crate.

use std::error::Error;

use crate::csrf::CsrfError;

/// Failure from a store adapter.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The backend could not be reached or rejected the operation.
    #[error("store unavailable")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
    /// A unique key already exists.
    #[error("conflict")]
    Conflict,
    /// A stored value could not be (de)serialised.
    #[error("serialization failed")]
    Serialization(#[source] Box<dyn Error + Send + Sync>),
    /// The store does not implement this optional operation.
    #[error("operation not supported by this store")]
    Unsupported,
}

impl StoreError {
    /// Wrap any error as [`StoreError::Unavailable`].
    pub fn unavailable<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Unavailable(Box::new(e))
    }

    /// Wrap any error as [`StoreError::Serialization`].
    pub fn serialization<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Serialization(Box::new(e))
    }
}

/// Every authentication failure, with a stable browser-facing `code()` (FR-031).
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// No valid session or credential. `unauthenticated`, 401.
    #[error("unauthenticated")]
    Unauthenticated,
    /// Authenticated but not allowed. `forbidden`, 403.
    #[error("forbidden")]
    Forbidden,
    /// The session's scope does not cover this route. `insufficient_scope`, 403.
    #[error("insufficient_scope")]
    InsufficientScope,
    /// Unknown, expired or reused login state / challenge. `invalid_state`, 400.
    #[error("invalid_state")]
    InvalidState,
    /// The identity passed verification but fails the membership gate. `not_a_member`, 403.
    #[error("not_a_member")]
    NotAMember,
    /// A mutation failed the CSRF decision table. `csrf_rejected`, 403.
    #[error("csrf_rejected")]
    CsrfRejected(#[source] CsrfError),
    /// A token or code failed verification; the reason is logged, never returned. 401.
    #[error("invalid_token")]
    InvalidToken(String),
    /// A passkey assertion or registration failed. `invalid_credential`, 401.
    #[error("invalid_credential")]
    InvalidCredential,
    /// A passkey's signature counter went backwards. `credential_cloned`, 403.
    #[error("credential_cloned")]
    CredentialCloned,
    /// The authenticator did not verify the user. `user_verification_required`, 403.
    #[error("user_verification_required")]
    UserVerificationRequired,
    /// Refusing to delete the user's only credential. `last_credential`, 409.
    #[error("last_credential")]
    LastCredential,
    /// Unknown or already used recovery code. `invalid_recovery_code`, 401.
    #[error("invalid_recovery_code")]
    InvalidRecoveryCode,
    /// The invitation was used, replaced, withdrawn, has expired or never existed; which one is
    /// never said. `invitation_gone`, 410.
    #[error("invitation_gone")]
    InvitationGone,
    /// A credential points at a user the directory no longer knows. `unknown_user`, 403.
    #[error("unknown_user")]
    UnknownUser,
    /// The identity provider failed. `upstream_unavailable`, 502.
    #[error("upstream_unavailable")]
    Upstream(#[source] Box<dyn Error + Send + Sync>),
    /// A store failed. `internal`, 500; the cause is logged and hidden.
    #[error("internal")]
    Store(#[from] StoreError),
    /// Invalid configuration; startup only.
    #[error("invalid_config: {0}")]
    Config(String),
}

impl AuthError {
    /// Wrap any error as [`AuthError::Upstream`].
    pub fn upstream<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Upstream(Box::new(e))
    }

    /// The stable machine-readable code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::InsufficientScope => "insufficient_scope",
            Self::InvalidState => "invalid_state",
            Self::NotAMember => "not_a_member",
            Self::CsrfRejected(_) => "csrf_rejected",
            Self::InvalidToken(_) => "invalid_token",
            Self::InvalidCredential => "invalid_credential",
            Self::CredentialCloned => "credential_cloned",
            Self::UserVerificationRequired => "user_verification_required",
            Self::LastCredential => "last_credential",
            Self::InvalidRecoveryCode => "invalid_recovery_code",
            Self::InvitationGone => "invitation_gone",
            Self::UnknownUser => "unknown_user",
            Self::Upstream(_) => "upstream_unavailable",
            Self::Store(_) => "internal",
            Self::Config(_) => "invalid_config",
        }
    }

    /// The HTTP status this error maps to.
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::Unauthenticated
            | Self::InvalidToken(_)
            | Self::InvalidCredential
            | Self::InvalidRecoveryCode => 401,
            Self::Forbidden
            | Self::InsufficientScope
            | Self::NotAMember
            | Self::CsrfRejected(_)
            | Self::CredentialCloned
            | Self::UserVerificationRequired
            | Self::UnknownUser => 403,
            Self::InvalidState => 400,
            Self::LastCredential => 409,
            Self::InvitationGone => 410,
            Self::Upstream(_) => 502,
            Self::Store(_) | Self::Config(_) => 500,
        }
    }

    /// The fixed human-readable message for the code. Never includes the cause.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        match self {
            Self::Unauthenticated => "authentication required",
            Self::Forbidden => "not allowed",
            Self::InsufficientScope => "this session cannot perform that action",
            Self::InvalidState => "login state is missing, expired or already used",
            Self::NotAMember => "your account is not a member of this service",
            Self::CsrfRejected(_) => "request rejected by cross-site protection",
            Self::InvalidToken(_) => "credential could not be verified",
            Self::InvalidCredential => "passkey could not be verified",
            Self::CredentialCloned => "this passkey appears to have been cloned and is disabled",
            Self::UserVerificationRequired => "the authenticator must verify the user",
            Self::LastCredential => "cannot remove the last credential",
            Self::InvalidRecoveryCode => "recovery code is invalid or already used",
            Self::InvitationGone => "this invitation is no longer valid",
            Self::UnknownUser => "the user for this credential no longer exists",
            Self::Upstream(_) => "identity provider unavailable",
            Self::Store(_) => "internal error",
            Self::Config(_) => "invalid configuration",
        }
    }
}

impl From<AuthError> for mbr_errors::ApiError {
    fn from(e: AuthError) -> Self {
        let status = http::StatusCode::from_u16(e.status())
            .unwrap_or(http::StatusCode::INTERNAL_SERVER_ERROR);
        let api = Self::new(status, e.code(), e.message());
        match e {
            AuthError::Store(_) | AuthError::Upstream(_) | AuthError::Config(_) => {
                api.with_cause(e)
            }
            _ => api,
        }
    }
}

/// Result alias defaulting to [`AuthError`].
pub type Result<T, E = AuthError> = core::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_statuses_are_stable() {
        let cases: [(AuthError, &str, u16); 7] = [
            (AuthError::Unauthenticated, "unauthenticated", 401),
            (AuthError::InvalidState, "invalid_state", 400),
            (AuthError::NotAMember, "not_a_member", 403),
            (AuthError::LastCredential, "last_credential", 409),
            (AuthError::InvitationGone, "invitation_gone", 410),
            (AuthError::Store(StoreError::Conflict), "internal", 500),
            (AuthError::Upstream("x".into()), "upstream_unavailable", 502),
        ];
        for (e, code, status) in cases {
            assert_eq!(e.code(), code);
            assert_eq!(e.status(), status);
            let api: mbr_errors::ApiError = e.into();
            assert_eq!(api.code(), code);
            assert_eq!(api.status().as_u16(), status);
        }
    }

    #[test]
    fn invalid_token_reason_is_not_in_message() {
        let api: mbr_errors::ApiError = AuthError::InvalidToken("nonce mismatch".into()).into();
        assert_eq!(api.message(), "credential could not be verified");
    }
}
