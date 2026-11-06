//! Failure table. Only [`K8sAuthError::NoPrincipal`] is a request-time error (403
//! `forbidden`); the rest surface at startup.

use std::io;
use std::path::PathBuf;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum K8sAuthError {
    /// The impersonation layer has nobody to act as; the API server was not called.
    #[error("no principal to impersonate")]
    NoPrincipal,
    /// A user name or group cannot be carried in an HTTP header.
    #[error("identity contains characters that cannot appear in an HTTP header")]
    InvalidIdentity,
    /// Reading a token or key file failed (kind `NotFound` when it is missing).
    #[error("cannot read {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// The key file grants group or other access.
    #[error("{path} has mode {mode:04o}; it must not be readable by group or others (use 0400)")]
    InsecurePermissions {
        /// The file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// The key is not the right size.
    #[error("key must be {expected} bytes, got {actual}")]
    WrongLength {
        /// Required length.
        expected: usize,
        /// Observed length.
        actual: usize,
    },
    /// A configuration value is missing or malformed; names the variable, never its value.
    #[error("k8s auth configuration: {0}")]
    Config(String),
}

impl K8sAuthError {
    /// The stable error code: `forbidden` for [`Self::NoPrincipal`], `invalid_config` otherwise.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoPrincipal => "forbidden",
            Self::InvalidIdentity
            | Self::Io { .. }
            | Self::InsecurePermissions { .. }
            | Self::WrongLength { .. }
            | Self::Config(_) => "invalid_config",
        }
    }

    /// Whether this is [`Self::Io`] with kind `NotFound`.
    #[must_use]
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }

    pub(crate) fn io(path: &std::path::Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

impl From<mbr_config::ConfigError> for K8sAuthError {
    fn from(e: mbr_config::ConfigError) -> Self {
        Self::Config(e.to_string())
    }
}
