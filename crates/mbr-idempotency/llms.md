## Purpose
`Idempotency-Key` Tower layer for Axum. `IdempotencyLayer::new(store)` claims `(principal, key)` before an unsafe request (`POST`, `PUT`, `PATCH`, `DELETE`, …) reaches the handler, stores the first response, and replays it to retries with `Idempotent-Replayed: true` (status, `content-type`/`location`/`etag`, body). A retry while the first is still running gets 409 `idempotency-in-progress` with `Retry-After: 1`; the same key on a different request (SHA-256 of `method \n path?query \n body`) gets 422 `idempotency-key-reused`; a key that is not 1–255 bytes of visible ASCII gets 400 `idempotency-key-invalid`; a body over `max_body` gets 413 `idempotency-body-too-large`; a store outage gets 503 `idempotency-store-unavailable` (nothing ran). 2xx and 4xx are stored; 5xx, 401, 403, 408, 409, 425, 429, handler errors and responses over `max_body` are released so the retry runs the handler again. Builder: `.ttl(24 h)`, `.lease(60 s)`, `.max_body(1 MiB)`, `.require(false)`, `.clock(Arc<dyn Clock>)`, `.metrics(IdempotencyMetrics::register(&registry)?)` (`idempotent_replay_total`). Span `idempotency.claim` records `outcome = fresh|replay|in_flight|mismatch|released`. Stores implement the RPITIT port `IdempotencyStore` (`claim`, `complete`, `release`, `sweep`): `MemIdempotencyStore` always, `PgIdempotencyStore` with `postgres`. With `postgres`, `idempotent_insert(table, columns, conflict)` builds `INSERT … ON CONFLICT (…) DO UPDATE SET k = EXCLUDED.k RETURNING *, (xmax <> 0) AS again` for natural-key creates read as `Created<T> { value, again }`. Problem codes are `pub const`s in `codes`.

## When not to use
- Do not use it on safe methods; `GET`/`HEAD`/`OPTIONS`/`TRACE` pass through untouched by design.
- Do not use `MemIdempotencyStore` with more than one replica; records are per process. Use `PgIdempotencyStore`.
- Do not put it outside the auth layer when `auth` is on: without `CurrentPrincipal` every caller shares the `anonymous` namespace.
- Do not use it for streaming or very large responses; anything over `max_body` is passed through and never replayed.
- Do not use the generic layer when the endpoint can dedupe by a natural key and wants `again` in its own body; use `idempotent_insert`.
- Do not run `MIGRATOR` next to your own migrator; copy `migrations/0001_mbr_idempotency.sql` into your chain (every migrator shares `_sqlx_migrations`).
- Do not rely on `idempotent_insert` for rows with `NULL` in a conflict column; NULLs never conflict. Use `NOT NULL` or a `NULLS NOT DISTINCT` index (Postgres 15+).

## Features
- (default): the layer, `MemIdempotencyStore`, metrics. No sqlx (`make deps-check` asserts it).
- `postgres`: `PgIdempotencyStore`, `MIGRATOR` (`0001_mbr_idempotency.sql`), `TABLE`, `idempotent_insert`, `Created<T>`, `IdempotencyError::Database`.
- `auth`: key records by `mbr_auth_axum::CurrentPrincipal::id()` instead of `anonymous`.
- `integration`: Docker-backed Postgres tests (`make integration`); containers come from `mbr-store-testkit/integration`.

## Environment
None. TTL, lease, body limit and `require` are builder settings.

## Wiring example
```rust
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use mbr_idempotency::{Created, IdempotencyLayer, IdempotencyMetrics, IdempotencyStore, PgIdempotencyStore, MIGRATOR, idempotent_insert};

store.migrate_with(&MIGRATOR).await?;              // or copy the SQL into your chain
let idem = PgIdempotencyStore::new(store.pool().clone());
let app = Router::new()
    .route("/api/notes", post(create_note))
    .layer(IdempotencyLayer::new(idem.clone())
        .require(true)
        .metrics(IdempotencyMetrics::register(&registry)?))
    .layer(PrincipalLayer::new(auth_state));       // auth outside, so CurrentPrincipal is set
// periodically: idem.sweep(SystemTime::now()).await?;

// natural-key create (FR-041): build the SQL once, read `again`
static INSERT_LEAD: LazyLock<String> = LazyLock::new(|| {
    idempotent_insert("leads", &["team", "event", "raw", "scanned_at"], &["team", "event", "raw"]).expect("valid identifiers")
});
let Created { value: lead, again } = sqlx::query_as::<_, Created<Lead>>(INSERT_LEAD.as_str())
    .bind(team).bind(event).bind(raw).bind(scanned_at)
    .fetch_one(&pool).await?;
let status = if again { StatusCode::OK } else { StatusCode::CREATED };
```

## Test adapter
`MemIdempotencyStore::default()` (clones share state; `len()`, `is_empty()`, `get()` for assertions) with `.clock(Arc::new(FakeClock::epoch()))` drives every rule deterministically through `tower::ServiceExt::oneshot`: advance the clock past `lease` to reclaim an abandoned claim, past `ttl` to expire, then `store.sweep(clock.now())`. `tests/support/cases.rs` is the store-level conformance suite run against both stores.
