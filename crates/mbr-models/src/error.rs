//! [`ModelsError`] and its stable codes.

use std::path::PathBuf;

/// Everything that can go wrong in the store. [`code`](Self::code) is stable across releases.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ModelsError {
    /// The entry isn't in the store (or a file of it is missing).
    #[error("{entry} is not installed ({file} is missing)")]
    NotInstalled {
        /// The manifest's name.
        entry: String,
        /// The first missing file.
        file: String,
    },
    /// A download was needed and the store is offline.
    #[error("{entry} needs downloading and the store is offline")]
    Offline {
        /// The manifest's name.
        entry: String,
    },
    /// A file's size doesn't match its manifest.
    #[error("{entry}: {file} is {actual} bytes, expected {expected}")]
    SizeMismatch {
        /// The manifest's name.
        entry: String,
        /// The file's path in the entry.
        file: String,
        /// The size the manifest gives.
        expected: u64,
        /// The size found.
        actual: u64,
    },
    /// A file's SHA-256 doesn't match its manifest.
    #[error("{entry}: {file} does not match its SHA-256")]
    ChecksumMismatch {
        /// The manifest's name.
        entry: String,
        /// The file's path in the entry.
        file: String,
    },
    /// Not enough free space for what is missing.
    #[error("not enough disk space: {needed} bytes needed, {available} available")]
    InsufficientSpace {
        /// Bytes still to download, plus a margin.
        needed: u64,
        /// Bytes free on the store's filesystem.
        available: u64,
    },
    /// Removal while another handle holds the entry.
    #[error("{entry} is in use")]
    InUse {
        /// The manifest's name.
        entry: String,
    },
    /// The source could not be reached, or failed (timeouts, 5xx, refused redirects).
    #[error("{what}: source unreachable: {reason}")]
    Unreachable {
        /// The entry and file, or the repository.
        what: String,
        /// What happened, without URLs or credentials.
        reason: String,
    },
    /// The source has no such file (404).
    #[error("{what}: not found at the source")]
    NotFound {
        /// The entry and file, or the repository.
        what: String,
    },
    /// The source refused (401/403): a gated model with no token, or terms not accepted.
    #[error("{what}: the source refused access (a token, or accepting the terms, may be needed)")]
    Forbidden {
        /// The entry and file, or the repository.
        what: String,
    },
    /// A manifest breaks the rules.
    #[error("bad manifest: {reason}")]
    BadManifest {
        /// Which rule.
        reason: String,
    },
    /// The caller's cancellation token fired.
    #[error("cancelled")]
    Cancelled,
    /// Any other filesystem error.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
}

impl ModelsError {
    /// The stable code: `not_installed`, `offline`, `size_mismatch`, `checksum_mismatch`,
    /// `insufficient_space`, `in_use`, `unreachable`, `not_found`, `forbidden`,
    /// `bad_manifest`, `cancelled` or `io`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotInstalled { .. } => "not_installed",
            Self::Offline { .. } => "offline",
            Self::SizeMismatch { .. } => "size_mismatch",
            Self::ChecksumMismatch { .. } => "checksum_mismatch",
            Self::InsufficientSpace { .. } => "insufficient_space",
            Self::InUse { .. } => "in_use",
            Self::Unreachable { .. } => "unreachable",
            Self::NotFound { .. } => "not_found",
            Self::Forbidden { .. } => "forbidden",
            Self::BadManifest { .. } => "bad_manifest",
            Self::Cancelled => "cancelled",
            Self::Io { .. } => "io",
        }
    }

    pub(crate) fn bad(reason: impl Into<String>) -> Self {
        Self::BadManifest {
            reason: reason.into(),
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}

/// The crate's result type.
pub type Result<T, E = ModelsError> = std::result::Result<T, E>;
