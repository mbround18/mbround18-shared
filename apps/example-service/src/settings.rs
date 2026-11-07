//! Configuration: clap arg groups → `Loader` (defaults < TOML < env < CLI) → validated
//! `Settings`, plus the two bridges into other crates (`TelemetryConfig`, `DatabaseConfig`).

use clap::Parser;
use mbr_config::args::{DatabaseArgs, ListenArgs, OtelArgs, StaticDirArgs, TlsArgs};
use mbr_config::types::{DatabaseConfig, ListenConfig, OtelConfig, StaticDirConfig, TlsConfig};
use mbr_config::{ConfigError, Validate};
use mbr_events_nats::NatsArgs;
use mbr_telemetry::TelemetryConfig;
use serde::{Deserialize, Serialize};

#[derive(Parser, Serialize)]
#[command(name = "example-service", version, about)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub(crate) listen: ListenArgs,
    #[command(flatten)]
    pub(crate) static_dir: StaticDirArgs,
    #[command(flatten)]
    pub(crate) otel: OtelArgs,
    /// Database URLs never pass through the config overlay; see `database_config`.
    #[command(flatten)]
    #[serde(skip)]
    pub(crate) database: DatabaseArgs,
    #[command(flatten)]
    pub(crate) tls: TlsArgs,
    /// NATS settings resolve through `NatsConfig::from_lookup` (secrets, `_FILE` rules); they
    /// never pass through the config overlay.
    #[command(flatten)]
    #[serde(skip)]
    pub(crate) nats: NatsArgs,
    /// Directory for the filesystem blob store (`mbr-blob-fs`); unset disables it.
    #[arg(long, env = "BLOB_DIR", value_name = "DIR")]
    #[serde(skip)]
    pub(crate) blob_dir: Option<std::path::PathBuf>,
    /// Directory for resumable uploads (`staging/` and `files/`); default
    /// `example-service-uploads` under the OS temp directory.
    #[arg(long, env = "UPLOADS_DIR", value_name = "DIR")]
    #[serde(skip)]
    pub(crate) uploads_dir: Option<std::path::PathBuf>,
    /// File holding the 32-byte master key for `mbr-seal` (mode 0600 or stricter); unset
    /// disables sealing.
    #[arg(long, env = "MASTER_KEY_FILE", value_name = "FILE")]
    #[serde(skip)]
    pub(crate) master_key_file: Option<std::path::PathBuf>,
    #[command(subcommand)]
    #[serde(skip)]
    pub(crate) command: Option<Command>,
}

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// Load and validate the configuration, print it with secrets redacted, exit 0 or 2
    CheckConfig,
    /// Print the GraphQL SDL (or write it with `--out`), then exit; starts nothing
    ExportSchema(mbr_graphql_axum::export::ExportSchemaArgs),
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub(crate) listen: ListenConfig,
    pub(crate) static_dir: StaticDirConfig,
    pub(crate) otel: OtelConfig,
    pub(crate) tls: Option<TlsConfig>,
    /// Seconds to wait for in-flight requests on shutdown.
    pub(crate) drain_timeout_secs: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            listen: ListenConfig::default(),
            static_dir: StaticDirConfig::default(),
            otel: OtelConfig::default(),
            tls: None,
            drain_timeout_secs: 10,
        }
    }
}

impl Validate for Settings {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.drain_timeout_secs == 0 {
            return Err(ConfigError::invalid("drain_timeout_secs", "must be > 0"));
        }
        self.otel.validate()?;
        if let Some(tls) = &self.tls {
            tls.validate()?;
        }
        Ok(())
    }
}

/// `OTEL_*`, `APP_LOG`, `APP_LOG_FORMAT`, ... from the environment, with the fields the
/// `Loader` governs (endpoint, protocol, service name, log format) taken from `Settings` so CLI
/// flags and TOML keep their precedence.
pub(crate) fn telemetry_config(otel: &OtelConfig) -> TelemetryConfig {
    let from_settings = TelemetryConfig::from(otel.clone());
    let mut builder = TelemetryConfig::from_env("APP")
        .into_builder()
        .service_version(env!("CARGO_PKG_VERSION"))
        .protocol(from_settings.protocol);
    if let Some(endpoint) = from_settings.endpoint {
        builder = builder.endpoint(endpoint);
    }
    // `OtelConfig::log_format` has no "unset" state; its default must not override `APP_LOG_FORMAT`.
    if otel.log_format != mbr_config::types::LogFormat::default() {
        builder = builder.log_format(from_settings.log_format);
    }
    let service_name = otel
        .service_name
        .clone()
        .unwrap_or_else(|| env!("CARGO_PKG_NAME").to_owned());
    builder.service_name(service_name).finish()
}

/// Optional database: configured only when some `DATABASE_URL` variant is present.
pub(crate) fn database_config(args: DatabaseArgs) -> Result<Option<DatabaseConfig>, ConfigError> {
    match args.url() {
        Ok(_) => args.into_config().map(Some),
        Err(ConfigError::Missing { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}
