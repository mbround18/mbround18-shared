//! Errors for validation, rendering, planning and writing.

use std::path::PathBuf;

use crate::{Capability, Kind};

/// Why a project could not be generated or maintained.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The project name breaks the crate-name rules.
    #[error(
        "invalid project name {name:?}: {reason} (use lower-case ASCII letters, digits, `-` or `_`, starting with a letter)"
    )]
    InvalidName {
        /// The name given.
        name: String,
        /// Which rule it broke.
        reason: &'static str,
    },
    /// A capability is not available for the kind.
    #[error("capability `{capability}` is not available for kind `{kind}` (allowed: {})", list(.allowed))]
    Incompatible {
        /// The capability asked for.
        capability: Capability,
        /// The project kind.
        kind: Kind,
        /// What the kind accepts.
        allowed: Vec<Capability>,
    },
    /// A value could not be parsed (`--mbr-source`, a manifest field).
    #[error("invalid {what}: {input:?} ({expected})")]
    Parse {
        /// The field.
        what: &'static str,
        /// The text given.
        input: String,
        /// What would have been accepted.
        expected: &'static str,
    },
    /// The target directory has files and `--force` was not given.
    #[error("refusing: {} is not empty{}", .dir.display(), overwrite_note(.would_overwrite))]
    NotEmpty {
        /// The directory.
        dir: PathBuf,
        /// Paths that the plan would overwrite.
        would_overwrite: Vec<String>,
    },
    /// The template set is malformed (`set.toml`, a template, a `when` expression).
    #[error("template {path}: {reason}")]
    Template {
        /// The template or set file.
        path: String,
        /// What went wrong.
        reason: String,
    },
    /// `mbr.toml` is missing or unreadable.
    #[error("{}: {reason}", .path.display())]
    Manifest {
        /// The manifest path.
        path: PathBuf,
        /// What went wrong.
        reason: String,
    },
    /// A file could not be read or written.
    #[error("{}: {source}", .path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
}

/// `Result` with [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn template(path: impl Into<String>, reason: impl std::fmt::Display) -> Self {
        Self::Template {
            path: path.into(),
            reason: reason.to_string(),
        }
    }
}

fn list(caps: &[Capability]) -> String {
    if caps.is_empty() {
        return "none".to_owned();
    }
    caps.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn overwrite_note(paths: &[String]) -> String {
    if paths.is_empty() {
        String::new()
    } else {
        format!(
            "; --force would overwrite {} file(s): {}",
            paths.len(),
            paths.join(", ")
        )
    }
}
