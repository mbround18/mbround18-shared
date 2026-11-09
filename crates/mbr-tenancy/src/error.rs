use crate::{Action, Role};

/// Errors from tenancy checks, reference types and stores.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TenancyError {
    /// A value broke a rule; `field` names it and `reason` says which rule.
    #[error("{field}: {reason}")]
    Invalid {
        /// The field or argument.
        field: &'static str,
        /// The broken rule.
        reason: String,
    },
    /// The role may not perform the action (FR-701).
    #[error("role {role:?} may not {action:?}")]
    Forbidden {
        /// The member's role.
        role: Role,
        /// The refused action.
        action: Action,
    },
    /// The record does not exist in this tenant.
    #[error("not found: {0}")]
    NotFound(String),
    /// A store failed; the message is the adapter's.
    #[error("store: {0}")]
    Store(String),
}

/// `Result` with [`TenancyError`].
pub type Result<T, E = TenancyError> = std::result::Result<T, E>;

/// Problem codes for `mbr_errors::ApiError` (003).
pub mod codes {
    /// A value broke a validation rule.
    pub const INVALID: &str = "invalid";
    /// A text field is over its cap.
    pub const FIELD_TOO_LONG: &str = "field-too-long";
    /// The member's role does not allow the action.
    pub const FORBIDDEN: &str = "forbidden";
}
