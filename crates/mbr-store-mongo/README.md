# mbr-store-mongo

MongoDB adapter: TLS-enforced `MongoConfig`, typed collections, index reconciliation, `KvStore` and error classification.

```toml
[dependencies]
mbr-store-mongo = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["clap"] }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).

## Connecting

```rust
use mbr_store_mongo::{IndexSpec, MongoConfig, MongoKv, MongoStores, bson::doc};

let stores = MongoStores::connect(MongoConfig::from_env()?).await?;   // MONGODB_URI (or _FILE / _BASE64)
stores
    .ensure_indexes(&[
        IndexSpec::new("users", "email_1", doc! { "email": 1 }).unique(),
        MongoKv::<serde_json::Value>::ttl_index("settings"),
    ])
    .await?;
health.register(stores.clone());                                     // ping → Up, otherwise Down("mongodb: …")
let settings = MongoKv::<serde_json::Value>::new(&stores.collection::<bson::Document>("settings"));
```

- The URI must name a database (`/mydb`); `connect` fails with `Config("database missing from URI")` otherwise.
- TLS is required for any host other than `localhost`, `127.0.0.0/8` or `::1`. `mongodb+srv://` counts as TLS unless the URI says `tls=false`. Plaintext to another host is `Config("TLS required for <host>; …")` unless `MONGODB_DANGER_PLAINTEXT=true` or `.danger_plaintext(true)`.
- One `mongodb::Client` per `MongoStores`; clones share it. `server_selection_timeout` (default 5 s) also bounds the connect-time `ping` and `connectTimeoutMS`, so a dead or unreachable host fails fast as `Unavailable`.
- `ensure_indexes` creates named indexes; running it again is a no-op, and a definition that differs from the existing one under the same name is `Config`, never a silent change.
- `classify` maps duplicate keys to `Conflict { constraint: Some("<index>") }`, server selection, I/O, DNS and retryable server codes to `Unavailable`, authentication and invalid URIs to `Config` with fixed text. No error carries the URI.

## Key/value store

`MongoKv<V>` stores `{ _id: key, value: V, expires_at?: Date }`. Reads filter on `expires_at` against the injected clock, so an expired entry is gone immediately; the TTL index (`expires_at_ttl`) reclaims it within a minute. `list_prefix` uses an anchored `$regex` plus `_id > cursor`, pages in binary key order and tolerates writes between pages.

### Migrating from a hand-rolled `MongoStores`

bopomofo's `store-mongo` parses the URI, sets `server_selection_timeout`, picks the database and creates unnamed indexes on every start. With this crate the same shape is `MongoStores::connect(cfg)` plus a `&[IndexSpec]` list; give every index a name so re-runs stay no-ops, keep the collection types you already have, and replace `map_err(err)` with `.classify()`. Tests that read `MONGODB_TEST_URI` can use `mbr_store_testkit::containers::mongo()` instead.

## Memory adapter

`MemoryKv::new(clock)` from `mbr-store-core` (feature `mem`) implements the same `KvStore` contract against a `FakeClock` for unit tests.
