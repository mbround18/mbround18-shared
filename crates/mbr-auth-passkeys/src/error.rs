//! Ceremony failures: the `mbr-auth-core` table plus the passkey-management cases.

use mbr_auth_core::{AuthError, StoreError};
use mbr_auth_passkeys_verify::VerifyError;
use mbr_errors::ApiError;
use webauthn_rs_core::error::WebauthnError;

/// What a ceremony or management call can fail with.
#[derive(Debug, thiserror::Error)]
pub enum PasskeyError {
    /// The shared authentication error table (`invalid_state`, `invalid_credential`,
    /// `credential_cloned`, `user_verification_required`, `last_credential`,
    /// `invalid_recovery_code`, `unknown_user`, store and configuration failures).
    #[error(transparent)]
    Auth(#[from] AuthError),
    /// No such passkey for this user (404 `not_found`).
    #[error("passkey not found")]
    NotFound,
    /// A nickname that is empty after trimming, longer than 64 characters or contains control
    /// characters (400 `invalid_nickname`).
    #[error("nickname must be 1 to 64 printable characters")]
    InvalidNickname,
    /// The user has no usable passkey to approve with (403 `passkey_required`).
    #[error("register a passkey first")]
    PasskeyRequired,
    /// The relying-party configuration is unusable.
    #[error("passkey configuration: {0}")]
    Config(String),
}

impl PasskeyError {
    /// The stable error code.
    #[must_use]
    pub const fn code(&self) -> &str {
        match self {
            Self::Auth(e) => e.code(),
            Self::NotFound => "not_found",
            Self::InvalidNickname => "invalid_nickname",
            Self::PasskeyRequired => "passkey_required",
            Self::Config(_) => "internal",
        }
    }

    /// Map a verifier failure onto the shared table. Anything that is not a clear policy
    /// outcome becomes `invalid_credential`; the detail is logged, never returned.
    pub(crate) fn from_webauthn(e: WebauthnError) -> Self {
        match e {
            WebauthnError::UserNotVerified => Self::Auth(AuthError::UserVerificationRequired),
            WebauthnError::CredentialPossibleCompromise => Self::Auth(AuthError::CredentialCloned),
            other => {
                tracing::debug!(target: "mbr_auth", error = %other, "webauthn verification failed");
                Self::Auth(AuthError::InvalidCredential)
            }
        }
    }

    /// Map a refused signed approval the same way.
    pub(crate) fn from_verify(e: VerifyError) -> Self {
        if e == VerifyError::UserNotVerified {
            return Self::Auth(AuthError::UserVerificationRequired);
        }
        tracing::debug!(target: "mbr_auth", error = %e, code = e.code(), "signed approval refused");
        Self::Auth(AuthError::InvalidCredential)
    }
}

impl From<StoreError> for PasskeyError {
    fn from(e: StoreError) -> Self {
        Self::Auth(AuthError::Store(e))
    }
}

impl From<PasskeyError> for ApiError {
    fn from(e: PasskeyError) -> Self {
        match e {
            PasskeyError::Auth(auth) => auth.into(),
            PasskeyError::NotFound => Self::not_found("not_found", "passkey not found"),
            PasskeyError::InvalidNickname => Self::bad_request(
                "invalid_nickname",
                "nickname must be 1 to 64 printable characters",
            ),
            PasskeyError::PasskeyRequired => Self::forbidden(
                "passkey_required",
                "This action needs a registered passkey.",
            ),
            PasskeyError::Config(_) => Self::internal(e),
        }
    }
}
