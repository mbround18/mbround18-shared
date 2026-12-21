# mbr-config

Configuration for mbround18 services: secrets from `NAME` / `NAME_FILE` / `NAME_BASE64`, a layered
TOML + env + CLI `Loader`, standard `clap` argument groups (listen, static files, telemetry,
database, TLS), a `check-config` subcommand body and stable startup exit codes.

```toml
[dependencies]
mbr-config = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["clap", "figment"] }
```

```rust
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
```

Run it as `PORT=9001 my-service`, `APP_LISTEN__PORT=9001 my-service`, `my-service --port 9001` or
`my-service check-config`.

- Operator guide: [`docs/guides/config.md`](../../docs/guides/config.md)
- Adoption summary for assistants: [`llms.md`](llms.md)
- Features: `clap` (arg groups), `figment` (Loader, check-config), `dotenv` (`.env` loading, implies
  `figment`), `telemetry` (reserved for `mbr-telemetry` conversions)
