//! [`EncountersError`] and its problem codes.

use mbr_tenancy::TenancyError;

/// Errors from encounter rules and stores.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EncountersError {
    /// A value broke a rule; `field` names it and `reason` says which rule.
    #[error("{field}: {reason}")]
    Invalid {
        /// The field (`encounter` when the rule spans fields, FR-302).
        field: &'static str,
        /// The broken rule.
        reason: String,
    },
    /// The encounter does not exist in this tenant.
    #[error("not found: {0}")]
    NotFound(String),
    /// A store failed; the message is the adapter's.
    #[error("store: {0}")]
    Store(String),
    /// Linking or creating the person failed (feature `people`).
    #[cfg(feature = "people")]
    #[error(transparent)]
    People(#[from] mbr_people::PeopleError),
}

/// `Result` with [`EncountersError`].
pub type Result<T, E = EncountersError> = std::result::Result<T, E>;

impl From<TenancyError> for EncountersError {
    fn from(e: TenancyError) -> Self {
        match e {
            TenancyError::Invalid { field, reason } => Self::Invalid { field, reason },
            TenancyError::NotFound(s) => Self::NotFound(s),
            other => Self::Store(other.to_string()),
        }
    }
}

impl From<EncountersError> for TenancyError {
    fn from(e: EncountersError) -> Self {
        match e {
            EncountersError::Invalid { field, reason } => Self::Invalid { field, reason },
            EncountersError::NotFound(s) => Self::NotFound(s),
            other => Self::Store(other.to_string()),
        }
    }
}

/// Problem codes for `mbr_errors::ApiError` (003).
pub mod codes {
    /// A value broke a validation rule.
    pub const INVALID: &str = "invalid";
}
