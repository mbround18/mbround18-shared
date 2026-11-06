## Purpose
MongoDB adapter for the 007 storage ports. `MongoConfig` holds the URI as a secret and applies two rules before the driver sees it: the URI must name a database, and any non-loopback host must use TLS (`mongodb+srv://` counts) unless `danger_plaintext` is set. `MongoStores::connect` builds one `mongodb::Client`, pins the URI's database, caps `server_selection_timeout`/`connectTimeoutMS` (5 s default) and proves the connection with one `ping`; it hands out typed collections, reconciles named `IndexSpec`s idempotently (`ensure_indexes`) and implements `HealthCheck` (`mongodb`, `ping` within 2 s). `MongoKv<V, C: Clock>` implements the `KvStore` port over `{_id, value, expires_at}` documents with a read-side expiry filter and a TTL index. `classify` maps `mongodb::error::Error` onto `StoreError` (`Conflict` with the index name on duplicate keys, `Unavailable` for server selection, I/O, DNS, pool-cleared, retryable labels and codes, `Config` with fixed text for authentication, invalid URIs, TLS and index conflicts) and `ResultExt::classify` applies it to driver results.

## When not to use
- Do not use this for relational data with constraints and migrations; use `mbr-store-postgres`.
- Do not connect over plaintext off-loopback; the TLS rule fails fast and `danger_plaintext` exists for local Docker only.
- Do not rely on the TTL index alone for correctness; it runs about once a minute. Reads already hide expired entries.
- Do not run `ensure_indexes` with an index name that already exists under a different definition; it reports `Config` instead of rebuilding, so rename or drop the old index deliberately.
- Do not log or `Debug`-print the URI; `MongoConfig`, `MongoArgs` and `MongoStores` redact it, and errors from `classify` never contain it.

## Features
- `clap`: `MongoArgs`, a flattenable `clap::Args` group over `MONGODB_URI` / `MONGODB_URI_FILE` (`MONGODB_URI_BASE64` and `MONGODB_DANGER_PLAINTEXT` hidden) with `into_config()`.
- `mem`: Re-export of the in-memory stores from `mbr-store-core` for tests.
- `integration`: Testcontainers-backed MongoDB tests (run with `make test-integration`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `MONGODB_URI` | required | `mongodb://` or `mongodb+srv://` URI with the database path; read through `mbr-config` as a secret (`MONGODB_URI_FILE`, `MONGODB_URI_BASE64` also work) |
| `MONGODB_DANGER_PLAINTEXT` | `false` | Allow a non-TLS URI to a non-loopback host (logged as a warning) |

## Wiring example
```rust
use mbr_store_mongo::bson::{Document, doc};
use mbr_store_mongo::{IndexSpec, KvStore, MongoConfig, MongoKv, MongoStores};

async fn demo() -> mbr_store_mongo::Result<()> {
    let stores = MongoStores::connect(MongoConfig::from_env()?).await?;   // MONGODB_URI, TLS off loopback
    stores
        .ensure_indexes(&[
            IndexSpec::new("users", "email_1", doc! { "email": 1 }).unique(),
            MongoKv::<serde_json::Value>::ttl_index("settings"),            // expires_at_ttl
        ])
        .await?;                                                          // re-runs are no-ops
    // register `stores.clone()` as a hard health check: HealthCheck named "mongodb"
    let settings = MongoKv::<serde_json::Value>::new(&stores.collection::<Document>("settings"));
    settings.put("theme/42", serde_json::json!({ "dark": true }), None).await?;
    let entry = settings.get("theme/42").await?;
    assert!(entry.is_some());
    let users = stores.collection::<Document>("users");
    if let Err(e) = users.insert_one(doc! { "email": "a@b" }).await.map_err(mbr_store_mongo::classify) {
        assert!(matches!(e, mbr_store_mongo::StoreError::Conflict { .. }) || e.is_retryable());
    }
    Ok(())
}
```

## Test adapter
`MemoryKv::new(FakeClock)` from `mbr-store-core` (feature `mem`) implements `KvStore` without a server. Against MongoDB, `mbr_store_testkit::containers::mongo()` (feature `integration`) starts MongoDB 7 and returns an `Arc<Mongo>` whose `uri` already names the `mbr_test` database; build `MongoStores::connect(MongoConfig::new(mongo.uri.clone()))`, give every `MongoKv::with_clock(&coll, FakeClock::epoch())` its own collection name, and run `mbr_store_testkit::kv_conformance!(factory, ignore)` (6 rows: round-trip, miss, TTL via the fake clock, delete reporting, 250-key paging with concurrent writes, invalid cursors). Keep the `Arc<Mongo>` alive inside the value the factory returns so the shared container is removed when the last test finishes.
