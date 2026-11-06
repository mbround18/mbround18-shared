## Purpose
Health checks for services: a `HealthCheck` trait every adapter implements once, a `HealthChecks` registry that classifies checks as hard (a `Down` fails readiness with 503) or soft (a `Down` only degrades), runs them concurrently with a per-check timeout and panic isolation, and renders a `Report` as text or JSON. `Readiness` is a set of named flags for background syncs, usable as a check. Feature `axum` adds `health_router` serving `/healthz`, `/health/live` (constant `200 ok`, never runs checks) and `/readyz`, `/health/ready`.

## When not to use
- Do not add your own timeout inside a check; the registry applies one (default 5 s, `.timeout(..)`).
- Do not make a check do heavy work; `/readyz` runs every check on every probe (every 10 s per replica in fluxified). Run heavy work in a background task and expose a `Readiness` flag.
- Do not register the same name twice; `.hard`/`.soft` panic on duplicates at startup.

## Features
- `axum`: `health_router<S>(checks) -> axum::Router<S>` with the four routes and `Cache-Control: no-store`. The core (`HealthChecks::run()`, `Report::{status_code,text,json}`) has no HTTP dependency, so a CLI `readyz` subcommand or an MCP tool can reuse it.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| none | | Timeout, format and timestamp source are set in code on the builder. |

## Wiring example
```rust
use axum::Router;
use mbr_health::{HealthChecks, HealthFormat, Readiness, StaticCheck, health_router};

fn app(readiness: Readiness) -> Router {
    let checks = HealthChecks::new()
        .hard("readiness", readiness)                 // Down → 503 "readiness: not synced"
        .soft("cache", StaticCheck::up("cache"))      // Down → 200 degraded
        .format(HealthFormat::Json)
        .finish();
    Router::new().merge(health_router(checks))
}
// background task: readiness.set("synced", true); readiness.last_cycle(Instant::now());
```
Implementing a check: `impl HealthCheck for PgHealth { fn name(&self) -> &str { "db" } fn check(&self) -> impl Future<Output = Status> + Send { async { match sqlx::query("SELECT 1").execute(&self.pool).await { Ok(_) => Status::Up, Err(e) => Status::down(e.to_string()) } } } }`. Reasons are one line and user-safe; they appear in the 503 body.

## Test adapter
`StaticCheck::new("db", Status::down("db unreachable"))` is a check with a fixed answer; `Readiness::flags(&["synced"])` flips at runtime via `set`. Every adapter's test suite calls `mbr_health::testkit::assert_check_contract(&check).await`, which asserts a stable non-empty name, resolution within 5 s, idempotence and `Status` round-tripping. Aggregation is tested without HTTP through `HealthChecks::run().await` (`report.overall`, `report.text()`, `report.json()`); use `.now_fn(|| fixed)` to pin the JSON `timestamp` and `#[tokio::test(start_paused = true)]` for timeouts.
