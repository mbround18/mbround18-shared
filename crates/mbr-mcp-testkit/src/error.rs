//! The testkit's error type.

use std::{io, path::PathBuf};

/// Everything the testkit can fail with.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The server binary could not be started.
    #[error("cannot spawn {}: {source}", bin.display())]
    Spawn {
        /// The binary that was asked for.
        bin: PathBuf,
        /// Why the OS refused.
        #[source]
        source: io::Error,
    },
    /// The server broke the stdio framing: a non-JSON stdout line, a closed stdout, a malformed reply.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// No reply to `method` within the 10 s deadline.
    #[error("no response to {method} within 10s")]
    Timeout {
        /// The JSON-RPC method that went unanswered.
        method: String,
    },
    /// The server answered with a JSON-RPC `error` object.
    #[error("json-rpc error {code}: {message}")]
    Rpc {
        /// JSON-RPC error code.
        code: i64,
        /// JSON-RPC error message.
        message: String,
    },
    /// Reading or writing a pipe or file failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// A reply or file was not the JSON it should be.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
}

/// `Result` with the testkit's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
