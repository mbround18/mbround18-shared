use mbr_tenancy::TenancyError;

/// Errors from tag sets, annotations and stores.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnnotationsError {
    /// A value broke a rule; `field` names it and `reason` says which rule.
    #[error("{field}: {reason}")]
    Invalid {
        /// The field or argument.
        field: &'static str,
        /// The broken rule.
        reason: String,
    },
    /// The tag is not in the tenant's tag set for the subject kind (FR-502).
    #[error("unknown tag {0:?}")]
    UnknownTag(String),
    /// A store failed; the message is the adapter's.
    #[error("store: {0}")]
    Store(String),
}

impl From<TenancyError> for AnnotationsError {
    fn from(e: TenancyError) -> Self {
        match e {
            TenancyError::Invalid { field, reason } => Self::Invalid { field, reason },
            other => Self::Store(other.to_string()),
        }
    }
}

/// `Result` with [`AnnotationsError`].
pub type Result<T, E = AnnotationsError> = std::result::Result<T, E>;

/// Problem codes for `mbr_errors::ApiError` (003).
pub mod codes {
    /// A value broke a validation rule.
    pub const INVALID: &str = "invalid";
    /// A tag is not in the tenant's tag set.
    pub const UNKNOWN_TAG: &str = "unknown-tag";
}
