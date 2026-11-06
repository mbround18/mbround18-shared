## Purpose
Configuration for mbround18 services: secrets from `NAME` / `NAME_FILE` / `NAME_BASE64`, a layered TOML + env + CLI `Loader`, standard `clap` argument groups (listen, static files, telemetry, database, TLS), a `check-config` subcommand body and stable startup exit codes (`Exit`, `StartError`: 0 ok, 1 other, 2 config, 3 dependency). The core reads nothing on its own; every entry point is bound to a `Lookup` and a `FileReader`, so tests never touch the process environment.

## When not to use
- Do not use for request-time or per-tenant settings; it models process startup configuration only.
- Do not read secrets with `std::env::var` next to it; go through `mbr_config::env::secret` or `DatabaseArgs::url` so `*_FILE` and `*_BASE64` keep working.
- Do not add clap `default_value`s to your own flags that overlay the `Loader`; an always-present flag would override TOML and env.

## Features
- `clap`: `args::{ListenArgs, StaticDirArgs, OtelArgs, DatabaseArgs, TlsArgs}` for `#[command(flatten)]`.
- `figment`: `Loader`, `LookupEnv`, `check_config::{check, run_check_config}`, `redact::to_toml`.
- `dotenv`: `Loader::new` loads `.env` once (implies `figment`). Local development only.
- `telemetry`: reserved; `From<OtelConfig> for mbr_telemetry::TelemetryConfig` lands with mbr-telemetry.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `HOST`, `PORT` | `0.0.0.0`, `8080` | Listen address (`--host`, `--port`) |
| `STATIC_DIR` | `./dist` | Built frontend; `index.html` must exist (`--static-dir`) |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | unset | OTLP collector; unset disables exporting |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `grpc` | `grpc` or `http/protobuf` |
| `OTEL_SERVICE_NAME` | crate name | Service name in telemetry |
| `LOG_FORMAT` | `text` | `text` or `json` |
| `DATABASE_URL` (`_FILE`, `_BASE64`) | required by `url()` | PostgreSQL DSN, secret |
| `OWNER_DATABASE_URL` (`_FILE`, `_BASE64`) | unset | DSN with DDL rights for migrations |
| `DATABASE_APP_ROLE` | unset | `SET ROLE` after connecting |
| `DATABASE_MAX_CONNECTIONS`, `DATABASE_MIN_CONNECTIONS` | `10`, `0` | Pool bounds |
| `DATABASE_ACQUIRE_TIMEOUT`, `DATABASE_IDLE_TIMEOUT`, `DATABASE_STATEMENT_TIMEOUT` | `5s`, unset, unset | Durations: `500ms`, `5s`, `2m` or seconds |
| `TLS_CERT`, `TLS_KEY` | unset | PEM paths; both set enables TLS |
| `TLS_REDIRECT_PORT` | unset | Plain-HTTP port redirecting to HTTPS |
| `PROXY_PROTOCOL_TRUSTED` | empty | Comma-separated CIDRs |
| `<PREFIX>_CONFIG` | unset | TOML file path; if set the file must exist |
| `<PREFIX>_SECTION__KEY` | | Any `Settings` key; `__` nests, values parse as TOML scalars, no arrays |

## Wiring example
```rust
use mbr_config::args::{DatabaseArgs, ListenArgs};
use mbr_config::types::ListenConfig;
use mbr_config::{ConfigError, Exit, Loader, StartResult, Validate};

#[derive(clap::Parser, serde::Serialize)]
struct Cli {
    #[command(flatten)] listen: ListenArgs,
    #[command(flatten)] #[serde(skip)] database: DatabaseArgs,
    #[command(subcommand)] #[serde(skip)] command: Option<Command>,
}
#[derive(clap::Subcommand)]
enum Command { /// Load and validate config, print it redacted, exit 0/2
    CheckConfig }

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings { listen: ListenConfig, drain_timeout_secs: u64 }
impl Validate for Settings {
    fn validate(&self) -> Result<(), ConfigError> {
        (self.drain_timeout_secs > 0).then_some(())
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
    let settings: Settings = loader.load()?;   // ConfigError → exit 2
    let db_url = cli.database.url()?;          // DATABASE_URL | _FILE | _BASE64 → SecretString
    let _ = (settings.listen.addr, db_url);
    Ok(())
}
```
`Loader::env_ignore(keys)` keeps listed `PREFIX_*` keys (named without the prefix) out of the settings merge; pass `mbr_telemetry::env::PREFIXED_KEYS` when mbr-telemetry reads the same prefix.

## Test adapter
`HashMap<String, String>` implements `Lookup` and `MemFs::new().with(path, contents)` implements `FileReader`. Build `Resolver::from_lookup(&map).with_fs(&fs)` to test secret resolution, or `Loader::new("APP").lookup(map).file("tests/fixtures/x.toml").env().cli(&cli).load::<Settings>()` to test the full merge without touching the process environment. `check_config::check::<Settings, _>(loader)` returns the redacted TOML as a `String`.
