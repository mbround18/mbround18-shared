//! [`SealError`]: deliberately uninformative about *why* authentication failed.

use std::io;
use std::path::PathBuf;

/// `Result` with [`SealError`].
pub type Result<T, E = SealError> = std::result::Result<T, E>;

/// Everything that can go wrong sealing, opening or loading keys.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SealError {
    /// Authentication failed on the key wrap or the payload: wrong key, wrong binding, or a
    /// modified byte. No further detail on purpose.
    #[error("sealed data failed authentication")]
    Tampered,
    /// The blob names a master key version the ring does not hold.
    #[error("sealed data uses unknown master key version {0}")]
    UnknownKeyVersion(u16),
    /// Not an MS1 blob (too short, wrong magic, or a legacy format that does not parse).
    #[error("malformed sealed blob: {0}")]
    Malformed(&'static str),
    /// The key file is readable by group or others.
    #[error("key file {path} has mode {mode:04o}; remove group/other access (chmod 0400)")]
    InsecureKeyFile {
        /// The offending file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// Key material was not 32 raw bytes, 64 hex characters or base64 of either.
    #[error("invalid master key material (expected 32 raw bytes or 64 hex characters)")]
    InvalidKeyMaterial,
    /// A key file could not be read or inspected.
    #[error("cannot read key file {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// Missing or inconsistent configuration (`MASTER_KEY*`, duplicate ring versions).
    #[error("seal configuration: {0}")]
    Config(String),
}
