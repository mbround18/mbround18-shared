//! The crate's error type.

/// Everything `mbr-mcp-clap` can fail with.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Two subcommand paths map to the same tool name.
    #[error("tool name `{name}` is used by both `{a}` and `{b}`; rename one of the subcommands")]
    Collision {
        /// The tool name both paths produce.
        name: String,
        /// The first path, space-separated.
        a: String,
        /// The second path, space-separated.
        b: String,
    },
    /// [`Bridge::annotate`](crate::Bridge::annotate) named no tool.
    #[error("no tool for `{0}`")]
    UnknownPath(String),
    /// A tool call's arguments do not fit the tool's schema. Shown to the client as-is.
    #[error("{0}")]
    Args(String),
    /// `mcp install` / `mcp uninstall` failed.
    #[error(transparent)]
    Install(#[from] mbr_mcp_install::Error),
    /// `mcp serve` failed.
    #[error(transparent)]
    Serve(#[from] mbr_mcp_core::Error),
    /// The running executable could not be located.
    #[error("cannot locate the running executable: {0}")]
    Io(#[from] std::io::Error),
}

/// `Result` with [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
