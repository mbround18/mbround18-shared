## Purpose
sqlx Postgres (and SQLite) adapter: hardened pool, error classification, advisory locks, keyset paging and a SKIP LOCKED job queue. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `postgres`: sqlx Postgres driver with rustls (ring).
- `sqlite`: `SqliteStore` for tests and single-node tools.
- `testkit`: `SchemaHarness`: apply migrations to a throwaway schema and drop it afterwards.
- `integration`: Testcontainers-backed Postgres tests (run with `make test-integration`).

## Environment
None yet.

## Wiring example
```rust
// use mbr_store_postgres::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
