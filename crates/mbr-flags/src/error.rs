//! The crate error type. No variant stores or prints a flag value.

use std::path::PathBuf;

/// Everything that can go wrong loading, reloading or reading flags.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FlagsError {
    /// A value does not fit its field's kind, or a file does not parse.
    #[error("flag source {source_name}: cannot use {key}: {reason}")]
    Parse {
        /// `env`, `file` or `mem`.
        source_name: &'static str,
        /// The flag name, environment variable or file path that failed.
        key: String,
        /// Why it failed; never echoes the value.
        reason: String,
    },
    /// The flag file is missing or unreadable.
    #[error("cannot read flag file {path}: {source}")]
    Read {
        /// The file that was read.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The flag file's extension is neither `toml` nor `json`.
    #[error("unsupported flag file format {path} (use .toml or .json)")]
    UnsupportedFormat {
        /// The offending path.
        path: PathBuf,
    },
    /// The merged document does not deserialise into the flags struct.
    #[error("flags do not match the flags struct: {source}")]
    Deserialize {
        /// The serde error (names the field and expected type).
        #[source]
        source: serde_json::Error,
    },
    /// The file watcher could not be installed.
    #[error("cannot watch flag file {path}: {reason}")]
    Watch {
        /// The watched file.
        path: PathBuf,
        /// Why the watcher failed.
        reason: String,
    },
    /// A flags extractor ran without a `FlagStore` or `FlagsLayer` (a wiring bug; 500).
    #[error("no flag store is wired for this request")]
    NoStore,
}

impl FlagsError {
    /// Stable machine-readable kind for logs: `parse`, `read`, `unsupported_format`,
    /// `deserialize`, `watch` or `no_store`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Parse { .. } => "parse",
            Self::Read { .. } => "read",
            Self::UnsupportedFormat { .. } => "unsupported_format",
            Self::Deserialize { .. } => "deserialize",
            Self::Watch { .. } => "watch",
            Self::NoStore => "no_store",
        }
    }
}

impl From<FlagsError> for mbr_config::StartError {
    fn from(e: FlagsError) -> Self {
        Self::Config(mbr_config::ConfigError::invalid("flags", e.to_string()))
    }
}

/// `Result` with [`FlagsError`].
pub type Result<T, E = FlagsError> = std::result::Result<T, E>;
