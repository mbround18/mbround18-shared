/// Why a record or an approval was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VerifyError {
    /// The verifier's own context, RP id or origin is unusable.
    #[error("verifier configuration: {0}")]
    Config(&'static str),
    /// The record is larger than [`MAX_RECORD_BYTES`](crate::MAX_RECORD_BYTES).
    #[error("the record is too large")]
    RecordTooLarge,
    /// The record isn't an approval record in canonical form.
    #[error("invalid record: {0}")]
    InvalidRecord(&'static str),
    /// The record is for another application or purpose.
    #[error("the record is for another context")]
    WrongContext,
    /// The stored public key can't be read.
    #[error("the public key can't be read")]
    InvalidKey,
    /// The assertion was made with another credential than the key's.
    #[error("the assertion is from another credential")]
    WrongCredential,
    /// The client data can't be read.
    #[error("the client data can't be read")]
    InvalidClientData,
    /// The client data's type isn't `webauthn.get`.
    #[error("the signature isn't from a passkey assertion")]
    WrongType,
    /// The passkey signed something other than this record.
    #[error("the passkey signed something else")]
    ChallengeMismatch,
    /// The assertion was made on another origin.
    #[error("the assertion is from another origin")]
    WrongOrigin,
    /// The assertion was made in another site's frame.
    #[error("the assertion was made in another site's frame")]
    CrossOrigin,
    /// The authenticator data can't be read.
    #[error("the authenticator data can't be read")]
    InvalidAuthenticatorData,
    /// The assertion was made for another RP id.
    #[error("the assertion is for another relying party")]
    WrongRpId,
    /// The authenticator didn't see a user.
    #[error("the user wasn't present")]
    UserNotPresent,
    /// The authenticator didn't verify the user by PIN or biometric.
    #[error("the user wasn't verified")]
    UserNotVerified,
    /// The backup flags contradict those from registration.
    #[error("the credential's backup eligibility changed")]
    BackupEligibilityChanged,
    /// The signature doesn't match the key.
    #[error("the signature is invalid")]
    InvalidSignature,
}

impl VerifyError {
    /// The stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "invalid_config",
            Self::RecordTooLarge => "record_too_large",
            Self::InvalidRecord(_) => "invalid_record",
            Self::WrongContext => "wrong_context",
            Self::InvalidKey => "invalid_key",
            Self::WrongCredential => "wrong_credential",
            Self::InvalidClientData => "invalid_client_data",
            Self::WrongType => "wrong_type",
            Self::ChallengeMismatch => "challenge_mismatch",
            Self::WrongOrigin => "wrong_origin",
            Self::CrossOrigin => "cross_origin",
            Self::InvalidAuthenticatorData => "invalid_authenticator_data",
            Self::WrongRpId => "wrong_rp_id",
            Self::UserNotPresent => "user_not_present",
            Self::UserNotVerified => "user_not_verified",
            Self::BackupEligibilityChanged => "backup_eligibility_changed",
            Self::InvalidSignature => "invalid_signature",
        }
    }
}
