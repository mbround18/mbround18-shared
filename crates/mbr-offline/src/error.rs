/// Errors from the policy core.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OfflineError {
    /// A configuration value is out of range; the message names it.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    /// A file of zero bytes cannot be uploaded in chunks.
    #[error("file is empty")]
    EmptyFile,
    /// `Retry-After` is neither delta-seconds nor an IMF-fixdate.
    #[error("invalid Retry-After value")]
    InvalidRetryAfter,
}
