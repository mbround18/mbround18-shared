//! The crate's error type.

use std::path::PathBuf;

/// Everything `mbr-mcp-core` can fail with. Tool-level variants render as the `isError` text
/// a client reads, so their `Display` is the contract.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A mutating verb was asked of a server started with `--read-only`.
    #[error("refused: {verb} is not allowed in read-only mode")]
    ReadOnly {
        /// What was refused, e.g. `compose down`.
        verb: String,
    },
    /// A destructive verb was asked without `confirm: true`.
    #[error("refused: {verb} {effect}; {hint}")]
    NeedsConfirmation {
        /// What was refused.
        verb: String,
        /// What it would have done, e.g. `deletes every unused image`.
        effect: String,
        /// How to proceed, usually [`crate::guard::DEFAULT_CONFIRM_HINT`].
        hint: String,
    },
    /// A request the server cannot act on; the detail is shown as-is.
    #[error("{detail}")]
    InvalidRequest {
        /// The message for the client.
        detail: String,
    },
    /// A `cwd` parameter that is not a directory.
    #[error("cwd `{}` is not a directory", path.display())]
    NotADirectory {
        /// The path after `~` expansion.
        path: PathBuf,
    },
    /// A size string such as `41.2MB` that does not parse.
    #[error("cannot parse `{input}` as a size")]
    ParseSize {
        /// The input as given.
        input: String,
    },
    /// Stdio failed underneath the server.
    #[error("transport error: {0}")]
    Transport(#[source] std::io::Error),
    /// The `rmcp` service failed to start or stopped with an error.
    #[error("server stopped: {0}")]
    Service(String),
}

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
