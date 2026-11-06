//! The crate's one error type.

/// Errors from `mbr-kube`. Codes are stable for matching; new variants may be added.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The Kubernetes API or client configuration failed.
    #[cfg(feature = "client")]
    #[error("kubernetes api: {0}")]
    Kube(#[from] kube::Error),
    /// A required environment variable is unset or empty.
    #[error("missing environment variable {0}")]
    MissingEnv(&'static str),
    /// A watch-backed store has not completed its first list.
    #[error("watcher not synced: {0}")]
    NotSynced(String),
    /// This replica no longer holds the leader lease.
    #[error("leader lease lost")]
    LeaseLost,
    /// A file could not be written (CRD output).
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (or YAML, mapped through `serde_json::Error::custom`) serialisation failed.
    #[error("serialisation: {0}")]
    Serde(#[from] serde_json::Error),
}

/// `Result` with [`Error`] as the default error.
pub type Result<T, E = Error> = core::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::Error as _;

    #[test]
    fn display_matches_the_data_model() {
        assert_eq!(
            Error::MissingEnv("POD_NAME").to_string(),
            "missing environment variable POD_NAME"
        );
        assert_eq!(
            Error::NotSynced("pods".into()).to_string(),
            "watcher not synced: pods"
        );
        assert_eq!(Error::LeaseLost.to_string(), "leader lease lost");
        assert_eq!(
            Error::Serde(serde_json::Error::custom("bad")).to_string(),
            "serialisation: bad"
        );
    }

    #[cfg(feature = "client")]
    #[test]
    fn kube_errors_are_prefixed() {
        let e = Error::from(kube::Error::LinesCodecMaxLineLengthExceeded);
        assert!(e.to_string().starts_with("kubernetes api: "));
    }
}
