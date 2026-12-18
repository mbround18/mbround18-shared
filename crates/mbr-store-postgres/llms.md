## Purpose
sqlx 0.9 Postgres adapter built from `mbr_config::types::DatabaseConfig`: `PgStore::builder(cfg).migrator(&MIGRATOR).connect()` validates `app_role`, refuses plaintext to non-loopback hosts (adds `sslmode=require` when the URL has none), runs the embedded migrations on a standalone **owner** connection, probes one session so a bad `SET ROLE` surfaces as `StoreError::Config` instead of a pool timeout, then opens a pool whose every connection runs `set_config('role')` and `set_config('statement_timeout')`. `classify(sqlx::Error) -> StoreError` (`ResultExt::classify`) maps SQLSTATEs to `Conflict { constraint }`, `NotFound`, retryable `Unavailable`, `MigrationDrift { version }` and `Config` with no connection string in any message. `migrate!()` / `migrations_build_script!()` embed `./migrations`; `SqliteStore` (feature `sqlite`) gives offline coverage of the same API; `SchemaHarness` (feature `testkit`) runs tests in a throwaway `mbr_test_<hex>` schema. `PgStore` and `SqliteStore` implement `mbr_health::HealthCheck` (`SELECT 1` inside `ready_timeout`, span `db.ready_check`). On top of the pool: `paging::fetch_page` (keyset paging on both drivers: `SELECT * FROM (<base_sql>) AS page WHERE (cols) > ($binds) ORDER BY cols LIMIT n+1`, tuple keysets of up to four values, span `db.page`), `lock::{advisory_xact_lock, key_for}` (`pg_advisory_xact_lock` on a transaction, SHA-256 namespaced keys, span `db.advisory_lock`), `rls::{set_current_user, CURRENT_USER_SETTING}` and `PgStore::begin_as(user_id)` (a transaction where `app.current_user_id` is set local to it with bound parameters, for row-level security policies on `current_setting('app.current_user_id', true)`; an empty id is `StoreError::Config`; span `db.rls`) and `jobs::PgJobQueue` (the `JobQueue` port over `mbr_jobs` with `FOR UPDATE SKIP LOCKED` claims, backoff computed in SQL, injectable `Clock`, spans `db.job_*`; `jobs::JOBS_MIGRATION` is the table DDL to copy into your migrations).

## When not to use
- Do not build a `PgPool` from `DATABASE_URL` by hand; you lose TLS enforcement, the role switch, the statement timeout and the redacted `Debug`.
- Do not run migrations as the serving role; keep `OWNER_DATABASE_URL` for DDL so the app role cannot alter tables at runtime (the builder warns when a migrator is set without it).
- Do not call `migrate_to(version)` in production; it exists for rollback tests.
- Do not treat `SqliteStore` as a production store; it is single-node and WAL-mode for tests and CLI tools.
- Do not pass user input as `order` columns or the jobs table name; both are interpolated identifiers and only `[a-z_][a-z0-9_]*` passes validation (`StoreError::Config` otherwise).
- Do not call `advisory_xact_lock` outside a transaction; the lock would be released immediately.
- Do not rely on `begin_as` alone for isolation: the table needs `ENABLE` and `FORCE ROW LEVEL SECURITY` and a policy in your migrations, and the app role must not own it or have `BYPASSRLS` (see `docs/guides/user-secrets.md`).
- Do not apply `JOBS_MIGRATION` through a second `Migrator` next to your own; copy the SQL into your migrations so one `_sqlx_migrations` table owns it.
- Deferred: Postgres LISTEN/NOTIFY (viki `notify.rs`, lyre `listener.rs`) is a future spec; Diesel repos adopt seal/blob/cache only.

## Features
- `postgres` (default): sqlx Postgres driver with rustls (ring); `PgStore`, `PgStoreBuilder`, `tls` hardening, `lock`, `jobs::PgJobQueue`, `paging`.
- `sqlite`: `SqliteStore::{connect(path), in_memory()}` with WAL + `foreign_keys=ON`, SQLite error codes in `classify`, and `paging::fetch_page` offline.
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

// paging, locks, jobs
use mbr_store_postgres::paging::fetch_page;
use mbr_store_postgres::lock::{advisory_xact_lock, key_for};
use mbr_store_postgres::jobs::PgJobQueue;
let page = fetch_page(db.pool(), "SELECT id, created_at, title FROM posts", &["created_at", "id"],
    cursor.as_ref(), Limit::clamp(requested, 50, 500), |p: &Post| (p.created_at, p.id)).await?;
let mut tx = db.begin().await?;
advisory_xact_lock(&mut tx, key_for("invoice", &invoice_id)).await?;   // released at commit/rollback
tx.commit().await.classify()?;
let jobs: PgJobQueue<EmailJob> = PgJobQueue::new(db.pool().clone());  // table mbr_jobs (JOBS_MIGRATION)
if let Some(job) = jobs.claim(&["email"], Duration::from_secs(60)).await? {
    jobs.complete(job.id).await?;                                       // or .fail(id, Backoff::default(), reason)
}
```

## Test adapter
`SqliteStore::in_memory()` + `store.migrate(&MIGRATOR)` runs the whole migrate / `migrate_to` / drift / unique-violation / health surface offline (`tests/sqlite_store.rs`). Against a real server, `mbr_store_testkit::containers::postgres()` returns an `Arc` with `url`, `owner_url` and `app_role = "app"` (hold the `Arc` for the test's lifetime: the container stops on the last drop), and `SchemaHarness::new(&store)` gives each test its own schema with `harness.migrate(&MIGRATOR)` and `harness.pool()`, dropped `CASCADE` on `teardown()` or `Drop`. `tests/pg_integration.rs` is the reference (`#[ignore]`, `make test-integration`). For the `classify` table, `tests/classify.rs` shows a fake `sqlx::error::DatabaseError` with a chosen SQLSTATE. `tests/sqlite_paging.rs` pages 250 rows offline; `tests/pg_jobs.rs` runs `mbr_store_testkit::job_queue_conformance!` against `PgJobQueue::with_clock(harness.pool().clone(), FakeClock)` after `sqlx::raw_sql(JOBS_MIGRATION)` on the harness pool, wrapping the queue so the container `Arc` and the harness outlive every test.
