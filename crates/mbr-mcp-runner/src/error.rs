//! Errors: only a process that could not be started (or an I/O failure while waiting on it).

/// Why a command could not be run. Timeouts and non-zero exits are not errors; they come
/// back as [`crate::CommandOutput`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The program could not be spawned (not installed, not executable, bad `current_dir`).
    #[error("`{program}` could not be run ({source})")]
    Spawn {
        /// The program as given to the `Command`.
        program: String,
        /// What the OS said.
        #[source]
        source: std::io::Error,
    },
    /// Waiting on the child failed after it started.
    #[error("i/o error while running command: {0}")]
    Io(#[source] std::io::Error),
}

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
