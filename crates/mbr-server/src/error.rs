//! [`ServeError`]: why a server could not start or stop cleanly.

use std::io;
use std::net::SocketAddr;

use mbr_config::{ConfigError, StartError};

/// Why `serve`/`spawn` failed. Converts into [`StartError`] with the matching exit code.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServeError {
    /// The loopback (or configured) listener could not be bound.
    #[error("cannot bind {addr}: {source}")]
    Bind {
        /// The address that was requested.
        addr: SocketAddr,
        /// The OS error.
        #[source]
        source: io::Error,
    },
    /// The listener has no local address.
    #[error("listener has no local address: {source}")]
    LocalAddr {
        /// The OS error.
        #[source]
        source: io::Error,
    },
    /// A `ServeOptions` value read from the environment is unusable.
    #[error("invalid {name}={value:?}: {reason}")]
    InvalidOption {
        /// Variable name, e.g. `SHUTDOWN_DRAIN_TIMEOUT`.
        name: &'static str,
        /// The offending value.
        value: String,
        /// Why it was rejected.
        reason: String,
    },
    /// The spawned server task panicked or was aborted.
    #[error("server task failed: {source}")]
    Join {
        /// The join error.
        #[source]
        source: tokio::task::JoinError,
    },
}

impl ServeError {
    /// Stable `snake_case` code for logs and problem bodies.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Bind { .. } => "bind",
            Self::LocalAddr { .. } => "local_addr",
            Self::InvalidOption { .. } => "invalid_option",
            Self::Join { .. } => "join",
        }
    }
}

impl From<ServeError> for StartError {
    /// `Bind`/`LocalAddr` → dependency (exit 3), `InvalidOption` → config (exit 2), else other (1).
    fn from(err: ServeError) -> Self {
        match err {
            ServeError::Bind { .. } | ServeError::LocalAddr { .. } => {
                Self::dependency("listener", err)
            }
            ServeError::InvalidOption {
                name,
                value: _,
                reason,
            } => Self::Config(ConfigError::invalid(name, reason)),
            ServeError::Join { .. } => Self::other(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind() -> ServeError {
        ServeError::Bind {
            addr: "127.0.0.1:80".parse().unwrap_or_else(|_| unreachable!()),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        }
    }

    #[test]
    fn codes_are_stable() {
        assert_eq!(bind().code(), "bind");
        assert_eq!(
            ServeError::LocalAddr {
                source: io::Error::other("x")
            }
            .code(),
            "local_addr"
        );
        assert_eq!(
            ServeError::InvalidOption {
                name: "SHUTDOWN_DRAIN_TIMEOUT",
                value: "abc".into(),
                reason: "not an integer".into(),
            }
            .code(),
            "invalid_option"
        );
    }

    #[test]
    fn exit_codes_follow_start_error() {
        assert_eq!(StartError::from(bind()).exit_code(), 3);
        let invalid = ServeError::InvalidOption {
            name: "SHUTDOWN_DRAIN_TIMEOUT",
            value: "abc".into(),
            reason: "not an integer".into(),
        };
        let start = StartError::from(invalid);
        assert_eq!(start.exit_code(), 2);
        assert!(
            start.to_string().contains("SHUTDOWN_DRAIN_TIMEOUT"),
            "{start}"
        );
    }

    #[test]
    fn display_names_the_address() {
        assert!(bind().to_string().starts_with("cannot bind 127.0.0.1:80"));
    }
}
