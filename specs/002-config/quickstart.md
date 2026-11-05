# Quickstart: mbr-config

```toml
# Cargo.toml
mbr-config = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["clap", "figment"] }
```

```rust
use mbr_config::{args::{ListenArgs, DatabaseArgs}, Loader, Validate, Exit, StartResult, ConfigError, types::{ListenConfig, DatabaseConfig}};

#[derive(clap::Parser, serde::Serialize)]
struct Cli { #[command(flatten)] listen: ListenArgs, #[command(flatten)] database: DatabaseArgs,
             #[command(subcommand)] #[serde(skip)] command: Option<Command> }
#[derive(clap::Subcommand)] enum Command { CheckConfig }

#[derive(Default, serde::Deserialize, serde::Serialize)] #[serde(deny_unknown_fields)]
struct Settings { listen: ListenConfig, database: Option<DatabaseConfig>, drain_timeout_secs: u64 }
impl Validate for Settings { fn validate(&self) -> Result<(), ConfigError> {
    (self.drain_timeout_secs > 0).then_some(()).ok_or_else(|| ConfigError::invalid("drain_timeout_secs", "must be > 0")) } }

fn main() -> Exit { run().into() }
fn run() -> StartResult {
    let cli = <Cli as clap::Parser>::parse();
    let loader = Loader::new("APP").file_opt("config.toml").env().cli(&cli);
    if let Some(Command::CheckConfig) = cli.command { return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader)); }
    let settings: Settings = loader.load()?;            // ConfigError → exit 2
    let db_url = cli.database.url()?;                   // DATABASE_URL | _FILE | _BASE64 → SecretString
    Ok(())
}
```

Run: `PORT=9001 my-service` · `APP_LISTEN__PORT=9001 my-service` · `my-service --port 9001` · `my-service check-config` (exit 0 / 2).
