# Storage, blobs, sealing and cache

Every mbround18 service that keeps state picks from the same nine crates, so one set of
environment variables, one TLS rule and one health shape fit every deployment in `fluxified`.
This guide is for people wiring a service; per-crate API detail lives in each crate's `llms.md`.

## Choosing a store

| Need | Crate | Port | Memory adapter for tests |
|---|---|---|---|
| Relational data, migrations, keyset paging, advisory locks, a jobs table | `mbr-store-postgres` | `sqlx::PgPool` via `PgStore`, `JobQueue` | `SqliteStore` (feature `sqlite`), `MemoryJobQueue` (`mbr-store-core/mem`) |
| Documents, TTL collections, settings keyed by string | `mbr-store-mongo` | `KvStore`, typed `Collection<T>` | `MemoryKv` (`mbr-store-core/mem`) |
| Files and uploads: S3, MinIO, RustFS, R2 | `mbr-blob-s3` | `BlobStore`, `Presigner` | `MemoryBlobStore` (`mbr-blob-core/mem`) |
| Files on one node or a mounted volume | `mbr-blob-fs` | `BlobStore` | `MemoryBlobStore` |
| Column encryption bound to a row (tokens, API keys, PII) | `mbr-seal` | `Sealer` | none needed; it is pure |
| Cache, distributed locks, rate limits, small queues | `mbr-cache-redis` | `Cache`, `Lock`, `Queue` | `MemoryCache` (feature `mem`) |
| Shared error type, cursors, `Limit`, the `KvStore`/`JobQueue` ports | `mbr-store-core` | | |
| Shared blob types and the `BlobStore` port | `mbr-blob-core` | | |
| Conformance suites and Docker containers for adapter tests | `mbr-store-testkit` | | |

Rules of thumb: a service owns one Postgres database and migrates it itself; Mongo is for
document-shaped data, never a second home for relational rows; blobs never go in a database
column; anything secret that must be read back goes through `mbr-seal` before it reaches a
column or a blob.

## Environment

Every adapter reads its settings through `mbr-config`, so each secret also accepts a
`_FILE` (mounted secret) and `_BASE64` form, and `Debug` output is redacted.

| Variable | Crate | Default | Meaning |
|---|---|---|---|
| `DATABASE_URL` | postgres | required | Serving DSN; `sslmode` absent means `require` off loopback |
| `OWNER_DATABASE_URL` | postgres | `DATABASE_URL` | DSN with DDL rights; migrations run here |
| `DATABASE_APP_ROLE` | postgres | unset | Role every pooled connection switches to |
| `DATABASE_MAX_CONNECTIONS`, `DATABASE_MIN_CONNECTIONS` | postgres | `10`, `0` | Pool bounds |
| `DATABASE_ACQUIRE_TIMEOUT_SECS`, `DATABASE_IDLE_TIMEOUT_SECS` | postgres | `5`, unset | Pool timeouts |
| `DATABASE_STATEMENT_TIMEOUT_MS` | postgres | unset | Per-connection statement timeout |
| `MONGODB_URI` | mongo | required | URI with the database path; `mongodb+srv://` implies TLS |
| `MONGODB_DANGER_PLAINTEXT` | mongo | `false` | Allow plaintext off loopback |
| `S3_BUCKET` | s3 | required | `bucket` or `bucket/prefix` |
| `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` | s3 | required | Static credentials |
| `S3_ENDPOINT`, `S3_PUBLIC_ENDPOINT` | s3 | AWS, unset | Custom endpoint; the one browsers reach for presigned URLs |
| `S3_REGION`, `S3_PATH_STYLE`, `S3_ALLOW_HTTP`, `S3_CORS_ORIGINS` | s3 | `us-east-1`, auto, `false`, unset | Signing region, addressing style, `http://` opt-in, CORS |
| `BLOB_DIR` | fs | unset | Root directory, read by the application's CLI flag |
| `MASTER_KEY` | seal | required | 64 hex characters; `MASTER_KEY_VERSION` (default `1`) and `MASTER_KEY_V<n>` for retired keys |
| `REDIS_URL` | redis | required | `rediss://`, or `redis://` on loopback |
| `REDIS_DANGER_PLAINTEXT` | redis | `false` | Allow `redis://` off loopback |
| `REDIS_DEGRADE_ON_ERROR` | redis | `false` | `get`/`set`/`delete` degrade to misses on transport errors; locks and queues never do |

## TLS rule and `danger_plaintext`

Postgres, Mongo and Redis share one rule: a connection to any host other than `localhost`,
`127.0.0.0/8` or `::1` must use TLS, and the adapter refuses to start otherwise with a
`StoreError::Config` that names the host and nothing else. The opt-out is explicit and
local-only: `.danger_plaintext(true)` on the builder or the matching `*_DANGER_PLAINTEXT`
variable, which logs a warning on every start. S3 has the same shape as `S3_ALLOW_HTTP`.
Production manifests in `fluxified` never set any of these; a Docker Compose file for a
laptop may.

## Health registration

Each store implements `mbr_health::HealthCheck` with a bounded probe (Postgres runs
`SELECT 1`, Mongo `ping`, the blob stores a `head`, Redis `PING`), each within 2 s so a stuck
dependency cannot stall `/readyz`. The name you register is the name in the response body.
Register the stores a request cannot be served without as **hard** and the rest as **soft**:

```rust
let health = HealthChecks::new()
    .hard("postgres", store.clone())
    .hard("blobs", blobs.clone())
    .soft("redis", cache.clone())
    .finish();
```

A hard check that is `Down` takes the pod out of the Service; a soft one only shows in the
`/readyz` body. `Sealer` has no check: it is proven once at startup with a seal/open round trip.
See [health.md](health.md) for the probe routes and timeouts.

## Migration recipes

**finops `finops-store`, fathom `keel/server/src/db.rs`.** Both hand-roll `PgPoolOptions` with
an `after_connect` that runs `SET ROLE`, an embedded `sqlx::migrate!()` and a separate migrate
step. Replace the three functions with `PgStore::builder(cfg).migrator(&MIGRATOR).connect()`:
`DATABASE_APP_ROLE` carries the role, `OWNER_DATABASE_URL` the DDL connection, and the pool
proves `SET ROLE` on one standalone connection before serving so a missing role is a startup
`Config` error instead of a pool timeout. Keep the `MIGRATOR` static; `mbr_store_postgres::migrate!()`
expands to the same macro. Map `sqlx::Error` with `.classify()` instead of a local `store_error`.
slam's `libs/store` follows the same recipe.

**viki `crates/db/src/security.rs`.** Replaces two XChaCha20-Poly1305 helpers that each read
their own base64 key and prefix ciphertexts with `v1`. `Sealer::builder(KeyRing::from_env()?)`
reads `MASTER_KEY[_FILE|_BASE64]`, versions keys through `MASTER_KEY_VERSION` and
`MASTER_KEY_V<n>`, and binds every ciphertext to `RecordBinding { table, id, tenant, schema_version }`
so a value copied between rows fails to open. Existing `v1:` blobs need a one-off re-seal job;
`rewrap` handles later key rotations. viki's RLS helpers (`set_rls_*`) stay in the application:
`PgStore` runs `SET ROLE` and `statement_timeout` per connection but leaves per-request session
variables to you.

**viki Redis.** Where viki reaches for a Redis client directly, `RedisCache::connect("svc", RedisConfig::from_env()?)`
gives the `Cache`, `Lock` and `Queue` ports with key namespacing per service, and `MemoryCache`
replaces a Redis container in unit tests.

**offroad `showcase-object-store`.** Wraps `object_store` for both S3 and a directory with
hand-written `list`/`get`/`put_file`/`copy`. `S3BlobStore::connect(S3Config::from_env()?)` and
`FsBlobStore::open(dir)` implement the same `BlobStore` trait, so the `ObjectSource`/`ObjectCache`
pair becomes two thin wrappers over `Arc<dyn BlobStore>`. Browser-facing headers move into
`PutOptions { content_type, cache_control, .. }`, uploads from the browser go through the
`Presigner` with `S3_PUBLIC_ENDPOINT`, and tests use `MemoryBlobStore` plus the
`blob_store_conformance!` suite instead of a MinIO fixture.

## Deferred

Postgres `LISTEN/NOTIFY` (viki `crates/db/src/notify.rs`, lyre `src/database/listener.rs`) is
not covered by `mbr-store-postgres`; it is a future spec that will keep the database-native
pattern rather than replace it with a bus. Repositories on Diesel adopt `mbr-seal`,
`mbr-blob-*` and `mbr-cache-redis` only; `make deps-check` proves none of those crates pulls
`sqlx` or `tokio-postgres`.
