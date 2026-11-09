use mbr_tenancy::TenancyError;

/// Errors from gathering and place checks and stores.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GatheringsError {
    /// A value broke a rule; `field` names it and `reason` says which rule.
    #[error("{field}: {reason}")]
    Invalid {
        /// The field or argument.
        field: &'static str,
        /// The broken rule.
        reason: String,
    },
    /// A store failed; the message is the adapter's.
    #[error("store: {0}")]
    Store(String),
}

impl GatheringsError {
    pub(crate) fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            reason: reason.into(),
        }
    }
}

impl From<TenancyError> for GatheringsError {
    fn from(e: TenancyError) -> Self {
        match e {
            TenancyError::Invalid { field, reason } => Self::Invalid { field, reason },
            other => Self::Store(other.to_string()),
        }
    }
}

/// `Result` with [`GatheringsError`].
pub type Result<T, E = GatheringsError> = std::result::Result<T, E>;
