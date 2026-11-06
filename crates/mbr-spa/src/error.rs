//! [`SiteError`]: the static directory is unusable.

use std::io;
use std::path::PathBuf;

use mbr_config::{ConfigError, StartError};

/// Why [`StaticSite`](crate::StaticSite) could not be built. Always a configuration error (exit 2).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SiteError {
    /// The configured path is not a directory.
    #[error("static dir {path} is not a directory")]
    NotADirectory {
        /// The configured path.
        path: PathBuf,
    },
    /// The directory has no `index.html`.
    #[error("static dir {path} has no index.html")]
    MissingIndex {
        /// The configured path.
        path: PathBuf,
    },
    /// The directory could not be read or canonicalised.
    #[error("cannot read static dir {path}: {source}")]
    Io {
        /// The configured path.
        path: PathBuf,
        /// The OS error.
        #[source]
        source: io::Error,
    },
    /// An API or immutable prefix does not start with `/`.
    #[error("invalid prefix {value:?}: must start with `/`")]
    InvalidPrefix {
        /// The offending prefix.
        value: String,
    },
}

impl SiteError {
    /// Stable `snake_case` code for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotADirectory { .. } => "static_dir_not_a_directory",
            Self::MissingIndex { .. } => "static_dir_missing_index",
            Self::Io { .. } => "static_dir_io",
            Self::InvalidPrefix { .. } => "static_dir_invalid_prefix",
        }
    }
}

impl From<SiteError> for StartError {
    fn from(err: SiteError) -> Self {
        Self::Config(ConfigError::invalid("static_dir", err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_exit_code() {
        let errors = [
            SiteError::NotADirectory {
                path: "./dist".into(),
            },
            SiteError::MissingIndex {
                path: "./dist".into(),
            },
            SiteError::Io {
                path: "./dist".into(),
                source: io::Error::from(io::ErrorKind::NotFound),
            },
            SiteError::InvalidPrefix {
                value: "api".into(),
            },
        ];
        let codes: Vec<&str> = errors.iter().map(SiteError::code).collect();
        assert_eq!(
            codes,
            [
                "static_dir_not_a_directory",
                "static_dir_missing_index",
                "static_dir_io",
                "static_dir_invalid_prefix"
            ]
        );
        for err in errors {
            let text = err.to_string();
            let start = StartError::from(err);
            assert_eq!(start.exit_code(), 2);
            assert!(start.to_string().contains(&text), "{start}");
        }
    }
}
