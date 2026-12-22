# mbr-idempotency

`Idempotency-Key` handling for Axum/Tower services: the first response per `(principal, key)` is stored and replayed to retries with `Idempotent-Replayed: true`, so a client that lost a response can safely send again.

```toml
[dependencies]
mbr-idempotency = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.1", features = ["postgres", "auth"] }
```

```rust
use axum::{Router, routing::post};
use mbr_idempotency::{IdempotencyLayer, MemIdempotencyStore};

async fn create_note() -> &'static str { "created" }

let app: Router = Router::new()
    .route("/api/notes", post(create_note))
    .layer(IdempotencyLayer::new(MemIdempotencyStore::default())); // or PgIdempotencyStore::new(pool)
```

With `postgres`, copy `migrations/0001_mbr_idempotency.sql` into your own migration chain (or run `MIGRATOR` on a database with no other chain), and use `idempotent_insert` for natural-key creates that report `again`.

See [`llms.md`](llms.md) and the contract in [`specs/014-offline-sync/contracts/idempotency.md`](../../specs/014-offline-sync/contracts/idempotency.md).
