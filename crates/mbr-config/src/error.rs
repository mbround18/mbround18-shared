//! The crate error type. No variant stores or prints a resolved value.

use std::path::PathBuf;

/// Everything that can go wrong while resolving or loading configuration.
///
/// `Display` names variables, paths, keys and reasons — never values. `Decode` deliberately
/// omits the offending text, and `parse` failures report the target type instead of the input.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// None of `NAME`, `NAME_FILE` or `NAME_BASE64` is set.
    #[error("missing configuration value {name} (also tried {name}_FILE and {name}_BASE64)")]
    Missing {
        /// The variable name as passed by the caller.
        name: String,
    },
    /// `NAME_FILE` points at a file that cannot be read as UTF-8 text, or is empty.
    #[error("cannot read {name}_FILE at {path}: {source}")]
    Read {
        /// The variable name as passed by the caller.
        name: String,
        /// The path that was read.
        path: PathBuf,
        /// The underlying I/O error (kind `NotFound`, `IsADirectory`, `PermissionDenied`, `InvalidData`).
        #[source]
        source: std::io::Error,
    },
    /// `NAME_BASE64` is not valid standard (padded) base64, or decodes to non-UTF-8.
    #[error("{name}_BASE64 is not valid standard base64")]
    Decode {
        /// The variable name as passed by the caller.
        name: String,
    },
    /// A layered load failed: missing file, unknown key, type mismatch. Display names the key and layer.
    #[cfg(feature = "figment")]
    #[error("configuration parse error: {source}")]
    Parse {
        /// The figment error, whose `Display` names the key path and the layer (boxed: it is large).
        #[source]
        source: Box<figment::Error>,
    },
    /// A value was present but rejected by validation or parsing.
    #[error("invalid configuration for {field}: {reason}")]
    Invalid {
        /// The field or variable that failed.
        field: String,
        /// Why it failed; must not echo the value.
        reason: String,
    },
}

impl ConfigError {
    /// Stable machine-readable kind: `missing`, `read`, `decode`, `parse` or `invalid`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Missing { .. } => "missing",
            Self::Read { .. } => "read",
            Self::Decode { .. } => "decode",
            #[cfg(feature = "figment")]
            Self::Parse { .. } => "parse",
            Self::Invalid { .. } => "invalid",
        }
    }

    /// Build an [`ConfigError::Invalid`].
    pub fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field: field.into(),
            reason: reason.into(),
        }
    }
}

/// Result alias used throughout the crate.
pub type Result<T, E = ConfigError> = core::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(ConfigError::Missing { name: "A".into() }.code(), "missing");
        let read = ConfigError::Read {
            name: "A".into(),
            path: "/run/secrets/a".into(),
            source: std::io::Error::from(std::io::ErrorKind::NotFound),
        };
        assert_eq!(read.code(), "read");
        assert_eq!(ConfigError::Decode { name: "A".into() }.code(), "decode");
        assert_eq!(ConfigError::invalid("f", "r").code(), "invalid");
    }

    #[test]
    fn read_display_names_variable_and_path() {
        let read = ConfigError::Read {
            name: "DB_PASSWORD".into(),
            path: "/run/secrets/db".into(),
            source: std::io::Error::from(std::io::ErrorKind::NotFound),
        };
        let text = read.to_string();
        assert!(text.contains("DB_PASSWORD_FILE"), "{text}");
        assert!(text.contains("/run/secrets/db"), "{text}");
    }

    #[test]
    fn decode_display_is_fixed_text() {
        let text = ConfigError::Decode {
            name: "TOKEN".into(),
        }
        .to_string();
        assert_eq!(text, "TOKEN_BASE64 is not valid standard base64");
    }

    #[test]
    fn invalid_constructor() {
        match ConfigError::invalid("f", "r") {
            ConfigError::Invalid { field, reason } => {
                assert_eq!(field, "f");
                assert_eq!(reason, "r");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
