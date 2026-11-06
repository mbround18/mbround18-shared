//! [`Error`] and the crate [`Result`] alias.

/// Everything that can go wrong while building the MCP router.
///
/// Every variant is a startup error: it is returned by [`MountTable::add`](crate::MountTable::add)
/// or [`MountTable::into_router`](crate::MountTable::into_router), before anything binds.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Two services were added at the same path (after trailing-slash normalisation).
    #[error("MCP service already mounted at {0}")]
    DuplicatePath(String),
    /// The path is not a usable mount point.
    #[error("mount path `{0}` must start with '/' and contain no whitespace")]
    InvalidPath(String),
    /// No auth layer was configured and unauthenticated serving was not opted into.
    #[error(
        "no auth layer configured; call HttpConfig::allow_unauthenticated() to serve MCP without credentials"
    )]
    AuthRequired,
    /// `into_router` was called on a table with no services.
    #[error("mount table has no services")]
    Empty,
}

/// `Result` with this crate's [`Error`] as the default error type.
pub type Result<T, E = Error> = std::result::Result<T, E>;
