## Purpose
Reference wiring of the mbround18-shared crates into one axum service. Read its `main.rs` (config, exit codes) and `lib.rs` (the axum `Router` with `health_router` and an `ApiError` route) to see how config, errors, health, telemetry, auth and storage are stitched together; copy what you need.

## When not to use
- Never depend on this crate. It is a worked example, not a library.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `PORT`, `HOST` | `8080`, `0.0.0.0` | Listen address (mbr-config `ListenArgs`). |
| `APP_CONFIG` | unset | TOML settings file; must exist if set. |
| `APP_*__*` | | Any `Settings` key, e.g. `APP_LISTEN__PORT=9000`, `APP_DRAIN_TIMEOUT_SECS=30`. |
| `DATABASE_URL` (`_FILE`, `_BASE64`) | unset | Optional database; see mbr-config. |

## Wiring example
```rust
fn main() -> Exit {
    let cli = Cli::parse();                                   // five flattened mbr-config arg groups
    let loader = Loader::new("APP").env().cli(&cli);          // defaults < APP_CONFIG < APP_* < flags
    if matches!(cli.command, Some(Command::CheckConfig)) {
        return Exit::from_code(mbr_config::run_check_config::<Settings, _>(loader));
    }
    run(cli, loader).into()                                   // StartResult → exit 0 / 1 / 2 / 3
}

pub fn app(readiness: Readiness) -> Router {                  // lib.rs; bound to a port in 005
    let checks = HealthChecks::new()
        .hard("readiness", readiness)
        .soft("static", StaticCheck::up("static"))
        .format(HealthFormat::Json)
        .finish();
    Router::new().route("/api/boom", get(boom)).merge(health_router(checks))
}
```

## Test adapter
None. `tests/check_config.rs` drives the built binary with `env_clear()` and `APP_CONFIG` fixtures; `tests/http.rs` drives `app()` in memory with `mbr_testkit_http` (`/healthz`, `/readyz` flipping 503 → 200, `/api/boom` logging its cause once); see `templates/Dockerfile` and CI for the image.
