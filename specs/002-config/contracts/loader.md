# Contract: layered `Loader`, `check-config` and startup exit codes (`feature = "figment"`)

## Layer order (ascending precedence)

| # | Layer | Provider | Metadata name (appears in `Parse` errors) |
|---|---|---|---|
| 1 | defaults | `Serialized::defaults(T::default())` | `defaults` |
| 2 | TOML file | `Toml::file(path)` — `.file()` required, `.file_opt()`/`<PREFIX>CONFIG` optional | the path |
| 3 | prefixed env | `LookupEnv { prefix: "PREFIX_", lookup }` (research R3) | `env (PREFIX_*)` |
| 4 | CLI overlay | pruned `Serialized` of the clap struct (research R4) | `cli` |

Then `T::validate()`; its error is returned unchanged.

## Env key mapping

`PREFIX_SECTION__KEY=value` → `section.key`. Rules: prefix stripped, remainder lowercased, `__` splits nesting, single `_` is kept inside a key (`APP_LISTEN__PORT` → `listen.port`; `APP_DATABASE__MAX_CONNECTIONS` → `database.max_connections`). Array indices via `__0` are not supported. Values are parsed by figment's `Value` coercion (`"9001"` → integer, `"true"` → bool).

`Loader::new(prefix)` normalises the prefix: uppercase, trailing underscores collapsed to exactly one (`"app"`, `"APP_"`, `"app__"` → `"APP_"`). `<PREFIX>CONFIG` (e.g. `APP_CONFIG`) names a TOML path consulted when `.env()` is enabled and no `.file*()` was given. The variable is optional; once set, the file it names must exist (a typo must not silently run the service on defaults).

## Loader API

```rust
let settings: Settings = Loader::new("APP")
    .file_opt("config.toml")        // or .file("config.toml") to require it
    .env()                          // APP_* + APP_CONFIG
    .cli(&cli)                      // clap struct implementing Serialize
    .load()?;                       // T: Deserialize + Serialize + Default + Validate
```

| Scenario | Result |
|---|---|
| `[listen] port = 9000` + `APP_LISTEN__PORT=9001` + `--port 9002` | `listen.addr.port() == 9002` |
| TOML has key not in `#[serde(deny_unknown_fields)]` struct | `Parse` whose Display contains the key and the file path |
| `.file("missing.toml")` | `Parse` whose Display contains `missing.toml` |
| `.file_opt("missing.toml")` | layer skipped, no error, `debug!` logged |
| `validate()` returns `Invalid { field: "drain_timeout", .. }` | returned verbatim |

Tests inject a `HashMap` with `.lookup(map)`; `.env()` then reads the map instead of the process environment.

## `check-config`

```rust
pub fn run_check_config<T, L>(loader: Loader<L>) -> std::process::ExitCode
where T: for<'de> Deserialize<'de> + Serialize + Default + Validate, L: Lookup;
```

| Outcome | stdout | stderr | exit |
|---|---|---|---|
| load + validate ok | effective config as TOML, every `SecretString` field rendered as the string `"[REDACTED]"` (`redact::to_toml`) | — | 0 |
| any `ConfigError` | — | `error: <Display>` | 2 |

Wiring (binary side):
```rust
#[derive(clap::Subcommand)] enum Command { /// Load and validate config, print it redacted, exit 0/2
    CheckConfig }
match cli.command {
    Some(Command::CheckConfig) => return Exit::from_code(run_check_config::<Settings, _>(loader)),
    None => serve(loader.load()?),
}
```
(`Exit::from_code(ExitCode) -> Exit` lets `main` keep one return type; the code is passed through `Termination::report` unchanged, so `check-config` exits 0 or 2 exactly as `run_check_config` decided.)

## Redaction helpers

```rust
#[derive(Deserialize, Serialize)]
struct Settings {
    #[serde(serialize_with = "mbr_config::redact::secret")]      // compile error if omitted: SecretString is not Serialize
    api_key: SecretString,
    #[serde(default, serialize_with = "mbr_config::redact::secret_opt")]
    webhook_secret: Option<SecretString>,
}
```
Output contains `api_key = "[REDACTED]"`; snapshot test SC-004 asserts the example service's output has no secret substring.

## Startup exit codes

```rust
fn main() -> mbr_config::Exit { run().into() }
fn run() -> mbr_config::StartResult { let s: Settings = Loader::new("APP").env().load()?; /* ? converts ConfigError → StartError::Config */ Ok(()) }
```

| Variant | Exit | Printed |
|---|---|---|
| `Ok(())` | 0 | nothing |
| `Err(StartError::Config(e))` | 2 | `error: <e Display>` on stderr |
| `Err(StartError::Dependency { what, source })` | 3 | `error: dependency <what> unavailable: <source>` |
| `Err(StartError::Other(e))` | 1 | `error: <e>` |

Integration test (SC-005 part 1) runs `example-service check-config` with `APP_CONFIG=tests/fixtures/bad.toml` via `std::process::Command` and asserts status 2; the exit-3 half of SC-005 lands with feature 006 (OIDC discovery) and is noted as deferred in tasks.
