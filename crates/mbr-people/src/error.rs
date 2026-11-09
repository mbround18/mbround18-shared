use mbr_tenancy::TenancyError;

/// Errors from people rules and stores.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PeopleError {
    /// A value broke a rule (a cap, an empty required value).
    #[error("{field}: {reason}")]
    Invalid {
        /// The field.
        field: &'static str,
        /// The broken rule.
        reason: String,
    },
    /// The person does not exist in this tenant.
    #[error("person not found: {0}")]
    NotFound(String),
    /// A code id already belongs to another person in the tenant.
    #[error("code {issuer}:{id} already belongs to another person")]
    CodeTaken {
        /// The code's issuer.
        issuer: String,
        /// The code's id.
        id: String,
    },
    /// The two people are in different tenants.
    #[error("people are in different tenants")]
    TenantMismatch,
    /// A store failed; the message is the adapter's.
    #[error("store: {0}")]
    Store(String),
}

impl From<TenancyError> for PeopleError {
    fn from(e: TenancyError) -> Self {
        match e {
            TenancyError::Invalid { field, reason } => Self::Invalid { field, reason },
            TenancyError::NotFound(what) => Self::NotFound(what),
            other => Self::Store(other.to_string()),
        }
    }
}

impl From<PeopleError> for TenancyError {
    fn from(e: PeopleError) -> Self {
        match e {
            PeopleError::Invalid { field, reason } => Self::Invalid { field, reason },
            PeopleError::NotFound(what) => Self::NotFound(what),
            other => Self::Store(other.to_string()),
        }
    }
}

/// `Result` with [`PeopleError`].
pub type Result<T, E = PeopleError> = std::result::Result<T, E>;

/// Problem codes for `mbr_errors::ApiError` (003).
pub mod codes {
    /// A value broke a validation rule.
    pub const INVALID: &str = "invalid";
    /// A code id already belongs to another person.
    pub const CODE_TAKEN: &str = "code-taken";
}
