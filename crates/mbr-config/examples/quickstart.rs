//! The README / quickstart wiring, compiled as an example so it cannot drift.
//! Run: `cargo run -p mbr-config --all-features --example quickstart -- --port 9001`

use mbr_config::args::{DatabaseArgs, ListenArgs};
use mbr_config::types::ListenConfig;
use mbr_config::{ConfigError, Exit, Loader, StartResult, Validate};

#[derive(clap::Parser, serde::Serialize)]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
    #[command(flatten)]
    #[serde(skip)]
    database: DatabaseArgs,
    #[command(subcommand)]
    #[serde(skip)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Load and validate config, print it redacted, exit 0/2
    CheckConfig,
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    listen: ListenConfig,
    drain_timeout_secs: u64,
}

impl Validate for Settings {
    fn validate(&self) -> Result<(), ConfigError> {
        (self.drain_timeout_secs > 0)
            .then_some(())
            .ok_or_else(|| ConfigError::invalid("drain_timeout_secs", "must be > 0"))
    }
}

fn main() -> Exit {
    let cli = <Cli as clap::Parser>::parse();
    let loader = Loader::new("APP").file_opt("config.toml").env().cli(&cli);
    if matches!(cli.command, Some(Command::CheckConfig)) {
        return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));
    }
    run(&cli, loader).into()
}

fn run(cli: &Cli, loader: Loader) -> StartResult {
    let settings: Settings = loader.load()?; // ConfigError → exit 2
    let db_url = cli.database.url()?; // DATABASE_URL | _FILE | _BASE64
    let _ = (settings.listen.addr, db_url);
    Ok(())
}
