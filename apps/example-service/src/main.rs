//! Reference service. Grows one crate at a time as features 002–010 land. Today it shows the
//! `mbr-config` wiring: clap arg groups → `Loader` (defaults < TOML < env < CLI) → validated
//! `Settings`, a `check-config` subcommand and exit codes via `Exit`; and the `mbr-telemetry`
//! wiring: `init` (never fails, console-only without a collector) and `shutdown().await` before
//! exit. The HTTP router (`mbr-health` probes, an `mbr-errors` route) lives in `lib.rs`; serving
//! arrives with 005.

use clap::Parser;
use mbr_config::args::{DatabaseArgs, ListenArgs, OtelArgs, StaticDirArgs, TlsArgs};
use mbr_config::types::{DatabaseConfig, ListenConfig, OtelConfig, StaticDirConfig, TlsConfig};
use mbr_config::{ConfigError, Exit, Loader, StartResult, Validate};
use mbr_telemetry::TelemetryConfig;
use serde::{Deserialize, Serialize};

#[derive(Parser, Serialize)]
#[command(name = "example-service", version, about)]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
    #[command(flatten)]
    static_dir: StaticDirArgs,
    #[command(flatten)]
    otel: OtelArgs,
    /// Database URLs never pass through the config overlay; see `database_config`.
    #[command(flatten)]
    #[serde(skip)]
    database: DatabaseArgs,
    #[command(flatten)]
    tls: TlsArgs,
    #[command(subcommand)]
    #[serde(skip)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Load and validate the configuration, print it with secrets redacted, exit 0 or 2
    CheckConfig,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    listen: ListenConfig,
    static_dir: StaticDirConfig,
    otel: OtelConfig,
    tls: Option<TlsConfig>,
    /// Seconds to wait for in-flight requests on shutdown.
    drain_timeout_secs: u64,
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

#[tokio::main]
async fn main() -> Exit {
    let cli = Cli::parse();
    // `APP_CONFIG=path/to.toml` is picked up by `.env()`; no file is required.
    let loader = Loader::new("APP")
        .env()
        .env_ignore(mbr_telemetry::env::PREFIXED_KEYS)
        .cli(&cli);
    if matches!(cli.command, Some(Command::CheckConfig)) {
        return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));
    }
    run(cli, loader).await.into()
}

async fn run(cli: Cli, loader: Loader) -> StartResult {
    let settings: Settings = loader.load()?;
    // Telemetry never blocks startup: a bad or unreachable collector degrades to console logs.
    let guard = mbr_telemetry::init(telemetry_config(&settings.otel));
    // Optional database: configured only when some DATABASE_URL variant is present.
    let database: Option<DatabaseConfig> = database_config(cli.database)?;
    tracing::info!(
        exporting = mbr_telemetry::is_exporting(),
        addr = %settings.listen.addr,
        "configuration loaded"
    );
    println!(
        "{} {} listening on {} (static {}, database {})",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        settings.listen.addr,
        settings.static_dir.dir.display(),
        if database.is_some() {
            "configured"
        } else {
            "none"
        },
    );
    // Flush spans and logs before the process ends; works on every runtime flavour.
    guard.shutdown().await;
    Ok(())
}

/// `OTEL_*`, `APP_LOG`, `APP_LOG_FORMAT`, ... from the environment, with the fields the
/// `Loader` governs (endpoint, protocol, service name, log format) taken from `Settings` so CLI
/// flags and TOML keep their precedence.
fn telemetry_config(otel: &OtelConfig) -> TelemetryConfig {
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

fn database_config(args: DatabaseArgs) -> Result<Option<DatabaseConfig>, ConfigError> {
    match args.url() {
        Ok(_) => args.into_config().map(Some),
        Err(ConfigError::Missing { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}
