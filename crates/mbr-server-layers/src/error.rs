//! [`HardeningError`]: a hardening option read from the environment or a builder is unusable.

use mbr_config::{ConfigError, StartError};

/// Why [`Hardening`](crate::Hardening) could not be built. Always a configuration error (exit 2).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HardeningError {
    /// An environment variable did not parse.
    #[error("invalid {name}={value:?}: {reason}")]
    InvalidEnv {
        /// Variable name.
        name: &'static str,
        /// The offending value.
        value: String,
        /// Why it was rejected.
        reason: String,
    },
    /// A CORS origin is not `scheme://host[:port]`.
    #[error("invalid CORS origin {value:?}: expected scheme://host[:port]")]
    InvalidOrigin {
        /// The offending value.
        value: String,
    },
    /// `*` was listed as an allowed origin; wildcard origins cannot carry credentials.
    #[error("CORS origin `*` cannot be combined with credentials; list the origins explicitly")]
    WildcardWithCredentials,
    /// The timeout status is not 408, 503 or 504.
    #[error("request timeout status must be 408, 503 or 504, got {status}")]
    InvalidTimeoutStatus {
        /// The rejected status code.
        status: u16,
    },
    /// The CSP header value is not a valid header.
    #[error("invalid Content-Security-Policy: {reason}")]
    InvalidCsp {
        /// Why it was rejected.
        reason: String,
    },
    /// Registering the request metrics families failed (names already taken).
    #[error("cannot register request metrics: {source}")]
    Metrics {
        /// The registry error.
        #[from]
        source: mbr_metrics_text::MetricsError,
    },
}

impl HardeningError {
    /// Stable `snake_case` code for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidEnv { .. } => "invalid_env",
            Self::InvalidOrigin { .. } => "invalid_origin",
            Self::WildcardWithCredentials => "cors_wildcard_with_credentials",
            Self::InvalidTimeoutStatus { .. } => "invalid_timeout_status",
            Self::InvalidCsp { .. } => "invalid_csp",
            Self::Metrics { .. } => "metrics_registration",
        }
    }

    /// The configuration field the error is about, for [`ConfigError::invalid`].
    const fn field(&self) -> &'static str {
        match self {
            Self::InvalidEnv { name, .. } => name,
            Self::InvalidOrigin { .. } | Self::WildcardWithCredentials => "CORS_ALLOWED_ORIGINS",
            Self::InvalidTimeoutStatus { .. } => "REQUEST_TIMEOUT_STATUS",
            Self::InvalidCsp { .. } => "CSP",
            Self::Metrics { .. } => "metrics",
        }
    }
}

impl From<HardeningError> for StartError {
    fn from(err: HardeningError) -> Self {
        Self::Config(ConfigError::invalid(err.field(), err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_exit_code() {
        let errors = [
            HardeningError::InvalidEnv {
                name: "BODY_LIMIT_BYTES",
                value: "x".into(),
                reason: "not an integer".into(),
            },
            HardeningError::InvalidOrigin {
                value: "nope".into(),
            },
            HardeningError::WildcardWithCredentials,
            HardeningError::InvalidTimeoutStatus { status: 500 },
            HardeningError::InvalidCsp {
                reason: "newline".into(),
            },
        ];
        let codes: Vec<&str> = errors.iter().map(HardeningError::code).collect();
        assert_eq!(
            codes,
            [
                "invalid_env",
                "invalid_origin",
                "cors_wildcard_with_credentials",
                "invalid_timeout_status",
                "invalid_csp"
            ]
        );
        for err in errors {
            let start = StartError::from(err);
            assert_eq!(start.exit_code(), 2, "{start}");
        }
    }

    #[test]
    fn invalid_env_names_the_variable() {
        let err = HardeningError::InvalidEnv {
            name: "CONCURRENCY_LIMIT",
            value: "0".into(),
            reason: "must be at least 1".into(),
        };
        let start = StartError::from(err);
        assert!(start.to_string().contains("CONCURRENCY_LIMIT"), "{start}");
        assert!(start.to_string().contains("must be at least 1"), "{start}");
    }
}
