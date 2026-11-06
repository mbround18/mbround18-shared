//! [`TelemetryConfig`]: everything `init` needs, built from code, from the environment, or both.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use mbr_config::Lookup;
use secrecy::{ExposeSecret as _, SecretString};
use url::Url;

use crate::env;
use crate::error::{Result, TelemetryError};
use crate::private::{Resolver, StdResolver, check_endpoint};

/// OTLP transport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Protocol {
    /// `http/protobuf` (default, port 4318, per-signal `/v1/*` paths).
    #[default]
    HttpProtobuf,
    /// `grpc` (port 4317).
    Grpc,
}

impl Protocol {
    /// The `OTel` spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HttpProtobuf => "http/protobuf",
            Self::Grpc => "grpc",
        }
    }
}

impl FromStr for Protocol {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "http/protobuf" => Ok(Self::HttpProtobuf),
            "grpc" => Ok(Self::Grpc),
            _ => Err("expected `grpc` or `http/protobuf`".to_owned()),
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Console log format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LogFormat {
    /// Human-readable lines; ANSI colour when the sink is a terminal.
    #[default]
    Text,
    /// One JSON object per line (cargo feature `json`).
    Json,
}

impl FromStr for LogFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err("expected `text` or `json`".to_owned()),
        }
    }
}

/// Factory for the console writer.
pub type MakeWriterFn = Arc<dyn Fn() -> Box<dyn Write + Send> + Send + Sync>;

/// Where console logs go.
#[derive(Clone, Default)]
#[non_exhaustive]
pub enum LogSink {
    /// Standard error (default; keeps stdout free for protocols such as MCP).
    #[default]
    Stderr,
    /// Standard output.
    Stdout,
    /// A custom writer factory (tests, files).
    Writer(MakeWriterFn),
}

impl fmt::Debug for LogSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stderr => f.write_str("Stderr"),
            Self::Stdout => f.write_str("Stdout"),
            Self::Writer(_) => f.write_str("Writer(..)"),
        }
    }
}

impl PartialEq for LogSink {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Stderr, Self::Stderr) | (Self::Stdout, Self::Stdout) => true,
            (Self::Writer(a), Self::Writer(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl FromStr for LogSink {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stderr" => Ok(Self::Stderr),
            "stdout" => Ok(Self::Stdout),
            _ => Err("expected `stderr` or `stdout`".to_owned()),
        }
    }
}

/// Which signals are exported. `OTEL_SDK_DISABLED=true` clears all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signals {
    /// Export spans.
    pub traces: bool,
    /// Export metrics.
    pub metrics: bool,
    /// Export log records through the tracing bridge.
    pub logs: bool,
}

impl Signals {
    /// Everything on.
    pub const ALL: Self = Self {
        traces: true,
        metrics: true,
        logs: true,
    };
    /// Everything off.
    pub const NONE: Self = Self {
        traces: false,
        metrics: false,
        logs: false,
    };

    /// At least one signal is enabled.
    #[must_use]
    pub const fn any(self) -> bool {
        self.traces || self.metrics || self.logs
    }
}

impl Default for Signals {
    fn default() -> Self {
        Self::ALL
    }
}

/// Per-signal endpoint overrides (`OTEL_EXPORTER_OTLP_{TRACES,METRICS,LOGS}_ENDPOINT`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignalEndpoints {
    /// Traces endpoint override.
    pub traces: Option<Url>,
    /// Metrics endpoint override.
    pub metrics: Option<Url>,
    /// Logs endpoint override.
    pub logs: Option<Url>,
}

/// Telemetry settings. Fields are public so tests can use struct-update syntax; prefer
/// [`TelemetryConfig::builder`] or [`TelemetryConfig::from_env`] in code.
#[derive(Clone, Debug)]
pub struct TelemetryConfig {
    /// `service.name`. Default `unknown_service` (warned about at `init`).
    pub service_name: String,
    /// `service.version`; adopters pass `env!("CARGO_PKG_VERSION")`.
    pub service_version: Option<String>,
    /// `service.instance.id`; `OTEL_SERVICE_INSTANCE_ID`, then `HOSTNAME`, else a UUID at `init`.
    pub service_instance_id: Option<String>,
    /// `deployment.environment.name`. Default `development`.
    pub environment: String,
    /// Base OTLP endpoint. `None` means console only.
    pub endpoint: Option<Url>,
    /// Per-signal endpoint overrides.
    pub signal_endpoints: SignalEndpoints,
    /// Transport.
    pub protocol: Protocol,
    /// Extra OTLP request headers (auth tokens). Redacted in `Debug`.
    pub headers: BTreeMap<String, SecretString>,
    /// Console format.
    pub log_format: LogFormat,
    /// `EnvFilter` directives. `None` means `info`.
    pub log_filter: Option<String>,
    /// Console writer.
    pub log_sink: LogSink,
    /// Sampler name (`OTEL_TRACES_SAMPLER`). `None` means `parentbased_always_on`.
    pub sampler: Option<String>,
    /// Sampler ratio for the `*traceidratio` samplers.
    pub sampler_arg: Option<f64>,
    /// Extra resource attributes; never override the explicit keys.
    pub resource_attributes: BTreeMap<String, String>,
    /// Which signals to export.
    pub signals: Signals,
    /// Refuse endpoints that resolve to public addresses.
    pub require_private_endpoint: bool,
    /// Metrics export interval.
    pub metrics_interval: Duration,
    /// Endpoint variables that failed to parse: `(variable, reason)`. `from_lookup` records them
    /// after warning; `try_init`/`validate` turn the first into [`TelemetryError::InvalidEndpoint`].
    pub invalid_endpoints: Vec<(&'static str, String)>,
    /// Normalised variable prefix (`"APP_"`) recorded by `from_lookup`, so errors can name the
    /// exact flag (`APP_OTEL_REQUIRE_PRIVATE`). `None` for builder-made configs. Ignored by
    /// `PartialEq`.
    pub env_prefix: Option<String>,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            service_name: env::UNKNOWN_SERVICE.to_owned(),
            service_version: None,
            service_instance_id: None,
            environment: env::DEFAULT_ENVIRONMENT.to_owned(),
            endpoint: None,
            signal_endpoints: SignalEndpoints::default(),
            protocol: Protocol::default(),
            headers: BTreeMap::new(),
            log_format: LogFormat::default(),
            log_filter: None,
            log_sink: LogSink::default(),
            sampler: None,
            sampler_arg: None,
            resource_attributes: BTreeMap::new(),
            signals: Signals::ALL,
            require_private_endpoint: false,
            metrics_interval: Duration::from_millis(env::DEFAULT_METRICS_INTERVAL_MS),
            invalid_endpoints: Vec::new(),
            env_prefix: None,
        }
    }
}

impl PartialEq for TelemetryConfig {
    fn eq(&self, other: &Self) -> bool {
        let headers_eq = self.headers.len() == other.headers.len()
            && self
                .headers
                .iter()
                .zip(other.headers.iter())
                .all(|((ka, va), (kb, vb))| ka == kb && va.expose_secret() == vb.expose_secret());
        headers_eq
            && self.service_name == other.service_name
            && self.service_version == other.service_version
            && self.service_instance_id == other.service_instance_id
            && self.environment == other.environment
            && self.endpoint == other.endpoint
            && self.signal_endpoints == other.signal_endpoints
            && self.protocol == other.protocol
            && self.log_format == other.log_format
            && self.log_filter == other.log_filter
            && self.log_sink == other.log_sink
            && self.sampler == other.sampler
            && self.sampler_arg == other.sampler_arg
            && self.resource_attributes == other.resource_attributes
            && self.signals == other.signals
            && self.require_private_endpoint == other.require_private_endpoint
            && self.metrics_interval == other.metrics_interval
            && self.invalid_endpoints == other.invalid_endpoints
        // `env_prefix` is provenance, not a setting: `from_lookup(.., &{})` equals `default()`.
    }
}

impl TelemetryConfig {
    /// Start from defaults.
    pub fn builder() -> TelemetryConfigBuilder {
        TelemetryConfigBuilder(Self::default())
    }

    /// Continue editing a config (`from_env(..).into_builder().service_version(..).finish()`).
    pub const fn into_builder(self) -> TelemetryConfigBuilder {
        TelemetryConfigBuilder(self)
    }

    /// Read the process environment. Never fails; parse problems are `warn!`ed and defaulted.
    #[must_use]
    pub fn from_env(prefix: &str) -> Self {
        Self::from_lookup(prefix, &mbr_config::ProcessEnv)
    }

    /// Read `lookup` (a `HashMap` in tests). Keys are listed in `contracts/env-vars.md`.
    #[must_use]
    pub fn from_lookup(prefix: &str, lookup: &impl Lookup) -> Self {
        env::from_lookup(prefix, lookup)
    }

    /// An endpoint is set and at least one signal is enabled.
    #[must_use]
    pub const fn exporting(&self) -> bool {
        self.endpoint.is_some() && self.signals.any()
    }

    /// Endpoint checks with the system resolver (see [`Self::validate_with`]).
    ///
    /// # Errors
    /// [`TelemetryError::InvalidEndpoint`] for a malformed endpoint variable;
    /// [`TelemetryError::PublicEndpoint`] when `require_private_endpoint` is set and the
    /// collector resolves to a public address.
    pub fn validate(&self) -> Result<()> {
        self.validate_with(&StdResolver)
    }

    /// [`Self::validate`] with an injectable resolver (tests pass a fake).
    ///
    /// # Errors
    /// As [`Self::validate`].
    pub fn validate_with(&self, resolver: &dyn Resolver) -> Result<()> {
        if let Some((variable, reason)) = self.invalid_endpoints.first() {
            return Err(TelemetryError::InvalidEndpoint {
                variable,
                reason: reason.clone(),
            });
        }
        check_endpoint(self, resolver)
    }
}

impl mbr_config::Validate for TelemetryConfig {
    fn validate(&self) -> std::result::Result<(), mbr_config::ConfigError> {
        Self::validate(self)
            .map_err(|e| mbr_config::ConfigError::invalid("endpoint", e.to_string()))
    }
}

impl From<mbr_config::types::OtelConfig> for TelemetryConfig {
    fn from(otel: mbr_config::types::OtelConfig) -> Self {
        let mut config = Self::default();
        if let Some(endpoint) = otel.endpoint {
            match Url::parse(&endpoint) {
                Ok(url) => config.endpoint = Some(url),
                Err(e) => {
                    tracing::warn!(
                        target: "mbr_telemetry::config",
                        variable = env::ENDPOINT,
                        error = %e,
                        "endpoint is not a valid URL; export disabled"
                    );
                    config
                        .invalid_endpoints
                        .push((env::ENDPOINT, e.to_string()));
                }
            }
        }
        config.protocol = match otel.protocol {
            mbr_config::types::OtlpProtocol::Grpc => Protocol::Grpc,
            mbr_config::types::OtlpProtocol::HttpProtobuf => Protocol::HttpProtobuf,
        };
        if let Some(name) = otel.service_name {
            config.service_name = name;
        }
        config.log_format = match otel.log_format {
            mbr_config::types::LogFormat::Text => LogFormat::Text,
            mbr_config::types::LogFormat::Json => LogFormat::Json,
        };
        config
    }
}

#[cfg(feature = "config-clap")]
impl From<mbr_config::args::OtelArgs> for TelemetryConfig {
    fn from(args: mbr_config::args::OtelArgs) -> Self {
        args.into_config().into()
    }
}

/// Owned, chainable editor for [`TelemetryConfig`].
#[derive(Clone, Debug)]
#[must_use = "call .finish() to get the TelemetryConfig"]
pub struct TelemetryConfigBuilder(TelemetryConfig);

impl TelemetryConfigBuilder {
    /// `service.name`.
    pub fn service_name(mut self, name: impl Into<String>) -> Self {
        self.0.service_name = name.into();
        self
    }

    /// `service.version`.
    pub fn service_version(mut self, version: impl Into<String>) -> Self {
        self.0.service_version = Some(version.into());
        self
    }

    /// `service.instance.id`.
    pub fn service_instance_id(mut self, id: impl Into<String>) -> Self {
        self.0.service_instance_id = Some(id.into());
        self
    }

    /// `deployment.environment.name`.
    pub fn environment(mut self, environment: impl Into<String>) -> Self {
        self.0.environment = environment.into();
        self
    }

    /// Base OTLP endpoint.
    pub fn endpoint(mut self, endpoint: Url) -> Self {
        self.0.endpoint = Some(endpoint);
        self
    }

    /// Transport.
    pub const fn protocol(mut self, protocol: Protocol) -> Self {
        self.0.protocol = protocol;
        self
    }

    /// Console format.
    pub const fn log_format(mut self, format: LogFormat) -> Self {
        self.0.log_format = format;
        self
    }

    /// `EnvFilter` directives.
    pub fn log_filter(mut self, filter: impl Into<String>) -> Self {
        self.0.log_filter = Some(filter.into());
        self
    }

    /// Console writer.
    pub fn log_sink(mut self, sink: LogSink) -> Self {
        self.0.log_sink = sink;
        self
    }

    /// Sampler name and optional ratio.
    pub fn sampler(mut self, name: impl Into<String>, arg: Option<f64>) -> Self {
        self.0.sampler = Some(name.into());
        self.0.sampler_arg = arg;
        self
    }

    /// One extra resource attribute.
    pub fn resource_attribute(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.0.resource_attributes.insert(key.into(), value.into());
        self
    }

    /// Which signals to export.
    pub const fn signals(mut self, signals: Signals) -> Self {
        self.0.signals = signals;
        self
    }

    /// Refuse public collectors.
    pub const fn require_private_endpoint(mut self, yes: bool) -> Self {
        self.0.require_private_endpoint = yes;
        self
    }

    /// One OTLP request header.
    pub fn header(mut self, name: impl Into<String>, value: SecretString) -> Self {
        self.0.headers.insert(name.into(), value);
        self
    }

    /// Metrics export interval.
    pub const fn metrics_interval(mut self, interval: Duration) -> Self {
        self.0.metrics_interval = interval;
        self
    }

    /// The finished config.
    #[must_use]
    pub fn finish(self) -> TelemetryConfig {
        self.0
    }
}
