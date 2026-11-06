//! The crate error type.

use std::path::PathBuf;

/// Setup and export failures. Request-time failures never surface here: they become GraphQL
/// errors in the response.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GraphqlError {
    /// A `GRAPHQL_*` variable has an invalid value.
    #[error("invalid {var}: {reason}")]
    Config {
        /// The variable that failed.
        var: &'static str,
        /// Why; never echoes the value.
        reason: String,
    },
    /// Writing the exported SDL failed.
    #[error("cannot write {path}: {source}")]
    Io {
        /// The target path.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The handlers could not be set up (for example an invalid path).
    #[error("graphql handler setup: {reason}")]
    Handler {
        /// What was wrong.
        reason: String,
    },
}

impl From<GraphqlError> for mbr_config::StartError {
    fn from(e: GraphqlError) -> Self {
        match e {
            GraphqlError::Config { var, reason } => {
                Self::Config(mbr_config::ConfigError::invalid(var, reason))
            }
            other => Self::other(other),
        }
    }
}

/// `Result` with [`GraphqlError`].
pub type Result<T, E = GraphqlError> = std::result::Result<T, E>;
