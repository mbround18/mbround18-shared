# Contract: `Idempotency-Key` Layer and Natural-Key Create (`mbr-idempotency`)

## Wiring (SC-005: one layer)

```rust
use mbr_idempotency::{IdempotencyLayer, MemIdempotencyStore};

let app = Router::new()
    .route("/api/notes", post(create_note))
    .layer(IdempotencyLayer::new(MemIdempotencyStore::default()));   // or PgIdempotencyStore::new(pool)
```

Place it inside the auth layer (so `CurrentPrincipal` is set) and outside handlers. With the
`postgres` feature, run `store.migrate_with(&mbr_idempotency::MIGRATOR)` once, or copy
`migrations/0001_mbr_idempotency.sql` into the app's chain.

## Behaviour

| Request | Response |
|---|---|
| Safe method (`GET`, `HEAD`, `OPTIONS`, `TRACE`) | passed through, header ignored |
| Unsafe method, no `Idempotency-Key`, `require(false)` | passed through |
| Unsafe method, no key, `require(true)` | `400` problem `idempotency-key-required` |
| Invalid key (empty, > 255, non-visible ASCII) | `400` problem `idempotency-key-invalid` |
| Body > `max_body` | `413` problem `idempotency-body-too-large` |
| First use of `(principal, key)` | handler runs; response stored per the rule below |
| Same key, same fingerprint, stored | stored status, allow-listed headers and body, plus `Idempotent-Replayed: true` |
| Same key, same fingerprint, in flight (lease valid) | `409` problem `idempotency-in-progress`, `Retry-After: 1` |
| Same key, different fingerprint | `422` problem `idempotency-key-reused` |
| Store unavailable | `503` problem `idempotency-store-unavailable` (retryable; nothing ran) |

Stored: 2xx and 4xx except 401, 403, 408, 409, 425, 429. Released (handler runs again on retry):
5xx, those transient 4xx, handler errors, responses whose body exceeds `max_body`. Every problem
`code` above is a `pub const` in `mbr_idempotency::codes`.

Metrics and traces: `idempotent_replay_total` (counter, no labels), and span
`idempotency.claim` with `outcome = fresh|replay|in_flight|mismatch|released`.

## Natural-key create (`postgres` feature, FR-041)

```rust
use mbr_idempotency::{Created, idempotent_insert};

static INSERT_LEAD: LazyLock<String> = LazyLock::new(|| {
    idempotent_insert("leads", &["team", "event", "raw", "scanned_at"], &["team", "event", "raw"])
        .expect("valid identifiers")
});
let Created { value: lead, again } = sqlx::query_as::<_, Created<Lead>>(&INSERT_LEAD)
    .bind(team).bind(event).bind(raw).bind(scanned_at)
    .fetch_one(&pool).await?;
let status = if again { StatusCode::OK } else { StatusCode::CREATED };
```

Generated SQL:
`INSERT INTO leads (team, event, raw, scanned_at) VALUES ($1, $2, $3, $4) ON CONFLICT (team, event, raw) DO UPDATE SET team = EXCLUDED.team RETURNING *, (xmax <> 0) AS again`.

Identifiers must match `^[a-z_][a-z0-9_]{0,62}$`; `conflict` must be non-empty and a subset of
`columns`. Caveat: NULLs in conflict columns never conflict (research R8).
