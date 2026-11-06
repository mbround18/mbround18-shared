//! Reference service. Grows one crate at a time as features 002–010 land. Today it shows the
//! `mbr-config` wiring: clap arg groups → `Loader` (defaults < TOML < env < CLI) → validated
//! `Settings`, a `check-config` subcommand and exit codes via `Exit`. The HTTP router
//! (`mbr-health` probes, an `mbr-errors` route) lives in `lib.rs`; serving arrives with 005.

use clap::Parser;
use mbr_config::args::{DatabaseArgs, ListenArgs, OtelArgs, StaticDirArgs, TlsArgs};
use mbr_config::types::{DatabaseConfig, ListenConfig, OtelConfig, StaticDirConfig, TlsConfig};
use mbr_config::{ConfigError, Exit, Loader, StartResult, Validate};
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

fn main() -> Exit {
    let cli = Cli::parse();
    // `APP_CONFIG=path/to.toml` is picked up by `.env()`; no file is required.
    let loader = Loader::new("APP").env().cli(&cli);
    if matches!(cli.command, Some(Command::CheckConfig)) {
        return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));
    }
    run(cli, loader).into()
}

fn run(cli: Cli, loader: Loader) -> StartResult {
    let settings: Settings = loader.load()?;
    // Optional database: configured only when some DATABASE_URL variant is present.
    let database: Option<DatabaseConfig> = database_config(cli.database)?;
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
    Ok(())
}

fn database_config(args: DatabaseArgs) -> Result<Option<DatabaseConfig>, ConfigError> {
    match args.url() {
        Ok(_) => args.into_config().map(Some),
        Err(ConfigError::Missing { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}
