//! The crate error type.

use std::net::IpAddr;

/// Everything that can go wrong while building telemetry. `init` turns each variant into one
/// `warn!` and a console-only subscriber; `try_init` returns it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TelemetryError {
    /// An OTLP exporter could not be constructed (bad endpoint for the transport, TLS setup, ...).
    #[error("telemetry exporter for {signal} could not be built: {source}")]
    Exporter {
        /// `traces`, `metrics` or `logs`.
        signal: &'static str,
        /// The SDK's error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// An endpoint variable did not parse as a URL.
    #[error("{variable} is not a valid endpoint URL: {reason}")]
    InvalidEndpoint {
        /// The environment variable that held the value.
        variable: &'static str,
        /// Parser message; never the value itself.
        reason: String,
    },
    /// The collector resolves to a public address while `require_private_endpoint` is set.
    #[error(
        "OTLP endpoint {host} resolves to public address {address}; refused because {flag}=true"
    )]
    PublicEndpoint {
        /// Host part of the endpoint URL.
        host: String,
        /// The offending resolved address.
        address: IpAddr,
        /// The variable that enabled the check (`<P>_OTEL_REQUIRE_PRIVATE`).
        flag: String,
    },
    /// `init`/`try_init` was already called in this process.
    #[error("telemetry already initialised in this process")]
    AlreadyInitialised,
    /// No tokio runtime is running; exporters cannot be driven.
    #[error("no tokio runtime detected; OTLP export disabled")]
    NoRuntime,
    /// The configuration asks for something this build left out.
    #[error("{feature} requested but the crate was built without the `{cargo_feature}` feature")]
    FeatureNotCompiled {
        /// Human description, e.g. `OTLP over gRPC`.
        feature: &'static str,
        /// The cargo feature to enable.
        cargo_feature: &'static str,
    },
}

impl TelemetryError {
    /// Stable `snake_case` code for logs and metrics.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Exporter { .. } => "exporter",
            Self::InvalidEndpoint { .. } => "invalid_endpoint",
            Self::PublicEndpoint { .. } => "public_endpoint",
            Self::AlreadyInitialised => "already_initialised",
            Self::NoRuntime => "no_runtime",
            Self::FeatureNotCompiled { .. } => "feature_not_compiled",
        }
    }
}

/// Result alias.
pub type Result<T, E = TelemetryError> = core::result::Result<T, E>;
