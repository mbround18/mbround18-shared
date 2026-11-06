## Purpose
sqlx 0.9 Postgres adapter built from `mbr_config::types::DatabaseConfig`: `PgStore::builder(cfg).migrator(&MIGRATOR).connect()` validates `app_role`, refuses plaintext to non-loopback hosts (adds `sslmode=require` when the URL has none), runs the embedded migrations on a standalone **owner** connection, probes one session so a bad `SET ROLE` surfaces as `StoreError::Config` instead of a pool timeout, then opens a pool whose every connection runs `set_config('role')` and `set_config('statement_timeout')`. `classify(sqlx::Error) -> StoreError` (`ResultExt::classify`) maps SQLSTATEs to `Conflict { constraint }`, `NotFound`, retryable `Unavailable`, `MigrationDrift { version }` and `Config` with no connection string in any message. `migrate!()` / `migrations_build_script!()` embed `./migrations`; `SqliteStore` (feature `sqlite`) gives offline coverage of the same API; `SchemaHarness` (feature `testkit`) runs tests in a throwaway `mbr_test_<hex>` schema. `PgStore` and `SqliteStore` implement `mbr_health::HealthCheck` (`SELECT 1` inside `ready_timeout`, span `db.ready_check`).

## When not to use
- Do not build a `PgPool` from `DATABASE_URL` by hand; you lose TLS enforcement, the role switch, the statement timeout and the redacted `Debug`.
- Do not run migrations as the serving role; keep `OWNER_DATABASE_URL` for DDL so the app role cannot alter tables at runtime (the builder warns when a migrator is set without it).
- Do not call `migrate_to(version)` in production; it exists for rollback tests.
- Do not treat `SqliteStore` as a production store; it is single-node and WAL-mode for tests and CLI tools.
- Keyset paging, advisory locks and `PgJobQueue` are the next phase of feature 007; use `mbr-store-core` cursors directly until then.

## Features
- `postgres` (default): sqlx Postgres driver with rustls (ring); `PgStore`, `PgStoreBuilder`, `tls` hardening.
- `sqlite`: `SqliteStore::{connect(path), in_memory()}` with WAL + `foreign_keys=ON`, plus SQLite error codes in `classify`.
- `testkit`: `SchemaHarness` (needs `postgres`).
- `integration`: marker for Docker-backed tests (`make test-integration`); containers come from `mbr-store-testkit/integration`.

## Environment
Read through `mbr_config::types::DatabaseArgs` / `DatabaseConfig`, never directly:

| Variable | Default | Meaning |
|---|---|---|
| `DATABASE_URL` (`_FILE`) | required | Serving DSN. Non-loopback hosts must use TLS: `sslmode` absent → `require`; `sslmode=disable`/`allow`/`prefer` → `StoreError::Config` unless `.danger_plaintext(true)`. |
| `OWNER_DATABASE_URL` (`_FILE`) | `DATABASE_URL` | DSN with DDL rights; migrations run here. |
| `DATABASE_APP_ROLE` | unset | Role every pooled connection switches to (`^[A-Za-z_][A-Za-z0-9_$]{0,62}$`); unknown role → `Config("SET ROLE … failed: 42704")` at startup. |
| `DATABASE_MAX_CONNECTIONS`, `DATABASE_MIN_CONNECTIONS` | `10`, `0` | Pool bounds; the first connection is acquired eagerly at `connect()`. |
| `DATABASE_ACQUIRE_TIMEOUT_SECS`, `DATABASE_IDLE_TIMEOUT_SECS` | `5`, unset | Pool timeouts. |
| `DATABASE_STATEMENT_TIMEOUT_MS` | unset | Applied per connection via `set_config`. |

## Wiring example
```rust
// build.rs
fn main() { mbr_store_postgres::migrations_build_script!(); }

// src/db.rs  (Cargo.toml also lists `sqlx = { workspace = true }`: migrate! names ::sqlx)
use mbr_store_postgres::{Migrator, PgStore, StoreError, migrate};
pub static MIGRATOR: Migrator = migrate!();            // ./migrations/0001_init.sql …

pub async fn connect(cfg: mbr_config::types::DatabaseConfig) -> Result<PgStore, mbr_config::StartError> {
    PgStore::builder(cfg)
        .migrator(&MIGRATOR)                              // run as OWNER_DATABASE_URL before the pool opens
        .ready_timeout(std::time::Duration::from_secs(2)) // HealthCheck budget
        .connect()
        .await
        .map_err(|e| match e {
            StoreError::Config(_) | StoreError::MigrationDrift { .. } => mbr_config::StartError::other(e),
            other => mbr_config::StartError::dependency("postgres", other),
        })
}

// main.rs
let db = db::connect(database_config).await?;
checks = checks.hard("postgres", db.clone());        // mbr_health::HealthChecks
let row = sqlx::query_as::<_, (i64,)>("SELECT value FROM example_counters WHERE name = $1")
    .bind("hits").fetch_one(db.pool()).await.classify()?; // StoreError → ApiError 404/409/503
```

## Test adapter
`SqliteStore::in_memory()` + `store.migrate(&MIGRATOR)` runs the whole migrate / `migrate_to` / drift / unique-violation / health surface offline (`tests/sqlite_store.rs`). Against a real server, `mbr_store_testkit::containers::postgres()` returns an `Arc` with `url`, `owner_url` and `app_role = "app"` (hold the `Arc` for the test's lifetime: the container stops on the last drop), and `SchemaHarness::new(&store)` gives each test its own schema with `harness.migrate(&MIGRATOR)` and `harness.pool()`, dropped `CASCADE` on `teardown()` or `Drop`. `tests/pg_integration.rs` is the reference (`#[ignore]`, `make test-integration`). For the `classify` table, `tests/classify.rs` shows a fake `sqlx::error::DatabaseError` with a chosen SQLSTATE.
