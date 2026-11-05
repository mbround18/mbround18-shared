# Contract: PgStore

Behaviour adopters and `mbr-server` may rely on. `mbr-store-postgres` implements it; `SqliteStore` implements the subset marked (S).

## Connect sequence

1. Validate `DatabaseConfig`: `app_role` matches `^[A-Za-z_][A-Za-z0-9_$]{0,62}$` or `StoreError::Config("invalid app_role")`.
2. Parse `url` into `PgConnectOptions`. TLS rule (research R4): if `ssl_mode` is `Disable`/`Allow`/`Prefer` and the host is not loopback and `danger_plaintext` is false → `StoreError::Config("TLS required for <host>; …")`. A URL with no `sslmode` is upgraded to `Require`.
3. Run migrations if a `Migrator` was supplied to the builder (`.migrator(&MIGRATOR)`) or when `migrate()` is called explicitly later: open **one** standalone connection from `owner_url` (or `url`; `warn!` once when `owner_url` is unset), run `Migrator::run`, close it. Never through the pool.
4. Build the serving pool with `PgPoolOptions`: `max_connections`, `min_connections`, `acquire_timeout`, `idle_timeout`, `test_before_acquire(true)`, `after_connect` hook (below).
5. Eagerly acquire and release one connection so a failing `after_connect` is reported by `connect` as `StoreError::Config("SET ROLE <role> failed: <sqlstate>")`.

## `after_connect` statements (in order, per physical connection)

| When | Statement | Binds |
|---|---|---|
| `app_role` set | `SELECT set_config('role', $1, false)` | role name |
| `statement_timeout` set | `SELECT set_config('statement_timeout', $1, false)` | `"<millis>ms"` |

Nothing else. `search_path` is not touched (the `SchemaHarness` test helper has its own pool).

## Migrations

- `migrate()` → `Ok(())` when up to date; `StoreError::MigrationDrift { version }` on `MigrateError::VersionMismatch`; stops at the first failure and applies nothing after it. (S)
- `migrate_to(version)` (feature `testkit`/`cfg(test)`) applies migrations with `version <= N` only. (S)
- `migrations_build_script!()` emits exactly `cargo:rerun-if-changed=migrations`. `migrate!()` expands to `sqlx::migrate!("./migrations")`, `migrate!("path")` forwards the path.
- The same `static MIGRATOR` works with `#[sqlx::test(migrator = "MIGRATOR")]` (re-exported as `mbr_store_postgres::sqlx::test`).

## Health (S)

- `HealthCheck::name()` = `"postgres"` (`"sqlite"`).
- `check()` runs `SELECT 1` on a pooled connection inside `ready_timeout` (default 2 s) → `Status::Up`; on error or timeout → `Status::Down("postgres: <kind>")` where `<kind>` is the `StoreError` variant name in snake_case (`unavailable`, `timeout`). Never contains host, user, URL or SQLSTATE text.
- Span `db.ready_check` with `db.system = "postgresql"` (`"sqlite"`), `otel.status_code`.

## Spans

Every helper that touches the database opens a span named `db.<op>` with `db.system`, `db.operation` and, where known, `db.sql.table`: `db.migrate`, `db.ready_check`, `db.advisory_lock`, `db.job_claim`, `db.job_complete`, `db.job_fail`, `db.page`. No span records SQL text or parameter values.

## Redaction

`Debug` for `PgStore`, `PgStoreBuilder`, `SqliteStore` prints `host`, `database`, `app_role`, `max_connections` only. `DatabaseConfig` (002) already redacts. Error messages produced by this crate never include the URL; errors wrapped in `StoreError::Other` keep sqlx's message, which does not include credentials for `Database` errors but may for `Configuration` errors — those are mapped to `Config("invalid database url")` without the source text.

## Advisory lock

`lock::advisory_xact_lock(conn, key)` = `SELECT pg_advisory_xact_lock($1)`; released by commit or rollback; `lock::key_for(ns, id)` = first 8 bytes big-endian of `sha256(ns || 0x00 || id)` as `i64`. Two transactions with the same key serialise; different keys do not block.

## Job queue (`PgJobQueue`)

- `claim(kinds, lease)`: single statement `UPDATE <table> SET leased_until = now() + $lease, attempts = attempts + 1 WHERE id = (SELECT id FROM <table> WHERE kind = ANY($kinds) AND completed_at IS NULL AND available_at <= now() AND (leased_until IS NULL OR leased_until < now()) ORDER BY available_at LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING ...`. N concurrent claimers never receive the same row.
- `complete(id)` sets `completed_at`; `fail(id, backoff, reason)` clears the lease, sets `available_at = now() + backoff.delay(attempts)` and `last_error`.
- `table` must match `^[a-z_][a-z0-9_]*$` (validated at construction) because it is interpolated as an identifier.

## Paging

`paging::fetch_page` appends the keyset predicate and `ORDER BY ... LIMIT limit + 1` to `base_sql` via `QueryBuilder`; `base_sql` must not end with `ORDER BY`/`LIMIT`. Invalid cursors → `StoreError::InvalidCursor` before any query runs.

## Features

| Feature | Adds |
|---|---|
| `postgres` (default) | `PgStore`, `lock`, `jobs::PgJobQueue`, `paging` |
| `sqlite` | `SqliteStore` (WAL, `foreign_keys = ON`, `in_memory()` with one connection) |
| `testkit` | `migrate_to`, `SchemaHarness` |
| `integration` | compiles container tests (`#[ignore]`) |

Default-features-off build exposes only re-exports of `mbr-store-core` and the macros.
