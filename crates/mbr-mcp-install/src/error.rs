//! Errors for reading, merging and writing assistant config files.

use std::path::PathBuf;

/// Why an install or uninstall did not happen. Nothing is written when one is returned.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file exists but is not a JSON object with an object-valued `mcpServers`.
    #[error("{} is not a valid MCP config: {reason}", path.display())]
    Config {
        /// The config file.
        path: PathBuf,
        /// What was wrong with it.
        reason: String,
    },
    /// Neither `HOME` nor the target's `*_CONFIG_PATH` is set.
    #[error("cannot determine the home directory; set <TARGET>_CONFIG_PATH")]
    NoHome,
    /// Reading, creating or replacing the file failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or directory involved.
        path: PathBuf,
        /// What the OS said.
        #[source]
        source: std::io::Error,
    },
    /// A target name other than `claude`, `gemini` or `copilot`.
    #[error("unknown target `{0}` (expected claude, gemini or copilot)")]
    UnknownTarget(String),
}

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
