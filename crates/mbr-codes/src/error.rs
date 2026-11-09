/// Errors from [`CodeResolver`](crate::CodeResolver) adapters. Reading itself never fails.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CodesError {
    /// The resolver's backend failed.
    #[error("code resolver: {0}")]
    Resolver(String),
}

/// `Result` with [`CodesError`].
pub type Result<T, E = CodesError> = std::result::Result<T, E>;
