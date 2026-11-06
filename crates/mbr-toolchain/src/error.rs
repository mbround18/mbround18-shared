//! Errors for detection, feeds and resolution.

use crate::Tool;

/// Why a toolchain question could not be answered.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A release feed could not be read or parsed.
    #[error("release data for {tool} unavailable: {reason}")]
    Feed {
        /// The feed's file stem (`nodejs`, `sops`).
        tool: String,
        /// What went wrong.
        reason: String,
    },
    /// A version string could not be parsed.
    #[error("could not read a {tool} version from {input:?}")]
    Parse {
        /// The tool.
        tool: Tool,
        /// The text that did not parse.
        input: String,
    },
    /// `--strict` and the version is out of support.
    #[error("{status} (--strict)")]
    Strict {
        /// The tool.
        tool: Tool,
        /// The status message.
        status: String,
    },
    /// A required tool is not installed and nothing can stand in for it.
    #[error("{tool} is not installed; install: {hint}")]
    Missing {
        /// The tool.
        tool: Tool,
        /// How to install it.
        hint: &'static str,
    },
    /// Filesystem error (cache).
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
