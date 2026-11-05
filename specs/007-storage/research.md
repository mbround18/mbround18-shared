# Research: Storage, Blobs, Sealing and Cache

Decisions are numbered; `Flagged` marks the ones the user should confirm before implementation.

## R1. Crate split and the extra `mbr-store-core` crate (Flagged)
- **Decision**: Add `mbr-store-core` holding `StoreError` (+ `From<StoreError> for ApiError`), `Cursor`/`Page`/`Keyset`, the `JobQueue` and `KvStore` ports and their `Memory*` fakes (feature `mem`). `mbr-store-postgres` and `mbr-store-mongo` depend on it; the Postgres crate re-exports everything so `mbr_store_postgres::StoreError` (spec FR-005) still resolves.
- **Rationale**: The spec puts `StoreError` in the Postgres crate but also uses it from Mongo (US5 scenario 3) and requires Mongo adopters never pull `sqlx` (US6). Constitution I forbids core types living behind a driver dependency.
- **Alternatives**: `mbr-store-postgres` with `sqlx` optional behind `postgres`/`sqlite` and Mongo depending on it with `default-features = false` (works, confusing to adopters; kept as fallback); duplicate error enums per adapter (two `ApiError` mappings to keep in sync).

## R2. Time crate: `chrono`
- **Decision**: `sqlx` feature `chrono` (not `time`); `chrono = "0.4"` with `serde` is the only time crate in this feature.
- **Rationale**: `object_store::ObjectMeta::last_modified` is `chrono::DateTime<Utc>`; `bson` exposes `chrono-0_4` for `DateTime`; every sibling repo already uses chrono. Choosing `time` would force conversions at both the blob and Mongo boundaries. Spec FR-001 also names `chrono`.
- **Alternatives**: `time` (smaller, no legacy API) rejected for the conversion cost; `jiff` not supported by sqlx 0.9 or bson.

## R3. `SET ROLE` semantics and pool `after_connect`
- **Decision**: `PgPoolOptions::after_connect(move |conn, _meta| Box::pin(async move { ... }))` runs once per physical connection and executes `SELECT set_config('role', $1, false)` with `app_role` bound as a parameter, then `SELECT set_config('statement_timeout', $1, false)` with the millisecond string when `statement_timeout` is set. `set_config(..., false)` is session-scoped, equivalent to `SET ROLE` / `SET statement_timeout`, and accepts bind parameters so no identifier quoting is needed. The role name is additionally validated against `^[A-Za-z_][A-Za-z0-9_$]{0,62}$` at `connect` so a bad config fails before any connection is opened. A `set_config` failure (role does not exist) surfaces as `sqlx::Error::Database` with SQLSTATE 22023 / 42704; `connect` eagerly acquires one connection (`pool.acquire().await`) so this fails fast as `StoreError::Config("SET ROLE <role> failed: <sqlstate>")` without the URL.
- **Migrations**: run on a standalone `PgConnection::connect_with(owner_options)` (or the serving `url` when `owner_url` is unset), never through the pool, so the `after_connect` hook and therefore `SET ROLE` never apply to migrations. A `warn!` is logged when `owner_url` is unset. This is simpler than "the pool's first connection before SET ROLE" in the spec's edge case and has the same observable result.
- **Caveat documented**: application code that issues `RESET ROLE` or `SET ROLE` on a pooled connection leaks that state to the next borrower; the guide tells adopters to use `SET LOCAL` inside a transaction if they need a different role.
- **Pool knobs** from `DatabaseConfig`: `max_connections` (default 10), `min_connections`, `acquire_timeout` (5 s), `idle_timeout`, `test_before_acquire(true)`.

## R4. TLS hardening for Postgres, Mongo and Redis
- **Decision**: Each adapter parses the URL and requires TLS unless (a) the host is loopback (`localhost`, `127.0.0.0/8`, `::1`) or (b) `danger_plaintext = true` on the adapter's builder. Postgres: parse `PgConnectOptions`, read `ssl_mode`; `Disable`/`Allow`/`Prefer` is rejected (`Prefer` silently downgrades) and upgraded to `Require` when the URL has no `sslmode` at all; `VerifyCa`/`VerifyFull` pass through. Mongo: `ClientOptions::parse` then check `tls` is `Tls::Enabled` (`mongodb+srv` implies TLS). Redis: scheme must be `rediss://`. Violation → `StoreError::Config("TLS required for <host>; set sslmode=require / tls=true / rediss:// or opt in with danger_plaintext")` (`CacheError::Config` for Redis); the message names the host, never the URL.
- **Rationale**: Hardened defaults from the planning brief; loopback exemption keeps docker-compose and testcontainers friction-free; the opt-in is a runtime flag (Constitution III) not a cargo feature.
- **Follow-up**: `DatabaseConfig` (002) has no `danger_plaintext` field; this feature keeps it on `PgStoreBuilder`. If 002 wants `DATABASE_DANGER_PLAINTEXT`, it is a one-line addition there (Flagged).

## R5. S3 presigning with `object_store` 0.14 (Flagged)
- **Finding**: `object_store` exposes `object_store::signer::Signer` (feature `aws` enables it for `AmazonS3`): `async fn signed_url(&self, method: http::Method, path: &Path, expires_in: Duration) -> Result<Url>` plus `signed_urls` for batches. It signs any method (GET, PUT, HEAD, DELETE) with SigV4 query parameters (`X-Amz-Algorithm`, `X-Amz-Credential`, `X-Amz-Date`, `X-Amz-Expires`, `X-Amz-SignedHeaders`, `X-Amz-Signature`), honours the configured endpoint and path/virtual-host style, and works with any `CredentialProvider` including static keys. It does **not** implement S3 POST-policy (browser `<form>`) uploads, and it does not let the caller pin `Content-Type` or `Content-Length` into the signature.
- **Decision**: `presign_get` and `presign_put` use `Signer::signed_url` on a second `AmazonS3` instance built from the same credentials but with `S3_PUBLIC_ENDPOINT` as its endpoint (the signature covers the `Host` header, so signing against the internal endpoint would not validate from the browser). `upload_ticket(key, ttl, constraints)` returns `UploadTicket { url, method: PUT, headers: [] , expires_at, max_size: Option<u64> }`; size and content-type constraints are enforced by the adopter's completion step (`head` the object and compare) rather than by the signature. Browser uploads use `fetch(url, { method: "PUT", body })`, which requires `PUT` in the bucket CORS rules (`apply_cors` default rule includes it).
- **Fallback**: a `presign-rusty` feature with a thin `rusty-s3` POST-policy module is **not** planned. It is only warranted if slam's upload flow needs server-enforced size/content-type policy conditions at signature level; the user should confirm presigned PUT is acceptable for slam before implementation.
- **Alternatives**: `aws-sdk-s3` presigning (heavy, second S3 stack); keep slam's rusty-s3 client (3.2k lines, the thing being retired).

## R6. Bucket creation and CORS (Flagged)
- **Finding**: `object_store` has no bucket-level operations (no CreateBucket, HeadBucket, PutBucketCors). `rusty-s3` has CreateBucket/HeadBucket but no CORS action either.
- **Decision**: Feature `bucket-admin` adds `aws-sigv4` (request signing only, no SDK client) and `reqwest` (rustls) to implement `ensure_bucket(create)` (HeadBucket → 404 → CreateBucket when `create`) and `apply_cors(&[CorsRule])` (PutBucketCors with a small `quick-xml` body; idempotent because PUT replaces the whole rule set). Without the feature, `ensure_bucket(false)` still works by issuing `list` with a 1-item limit and mapping a missing bucket to `BlobError::Config`; `ensure_bucket(true)` and `apply_cors` return `BlobError::Unsupported`.
- **Rationale**: keeps the default dependency tree to `object_store`; avoids hand-written SigV4; satisfies FR-012 for MinIO dev setups.

## R7. StoreError classification (sqlx, SQLite, Mongo)
- **Decision**: Classify by `sqlx::error::DatabaseError::kind()` first (driver-neutral: `UniqueViolation`, `ForeignKeyViolation` → `Conflict`), then by SQLSTATE class for Postgres, then by `sqlx::Error` variant. Full table in [contracts/error-classification.md](contracts/error-classification.md). Summary:

| Source | Condition | StoreError | retryable |
|---|---|---|---|
| sqlx `Database` | kind `UniqueViolation` / SQLSTATE 23505 | `Conflict { constraint }` | no |
| sqlx `Database` | kind `ForeignKeyViolation` / 23503 | `Conflict { constraint }` | no |
| sqlx `Database` | SQLSTATE 40001, 40P01 (serialization, deadlock) | `Unavailable` | yes |
| sqlx `Database` | SQLSTATE class 08 (connection), 53300, 57P01..57P03, 57014 (query cancelled by statement_timeout) | `Unavailable` | yes |
| sqlx `Database` | 42704 / 22023 from the `after_connect` hook | `Config` | no |
| sqlx `RowNotFound` | | `NotFound` | no |
| sqlx `PoolTimedOut`, `PoolClosed`, `Io`, `Tls`, `Protocol`, `WorkerCrashed` | | `Unavailable` | yes |
| sqlx `Migrate(VersionMismatch(v))` | | `MigrationDrift { version }` | no |
| sqlx `Configuration` | | `Config` | no |
| anything else | | `Other(source)` | no |
| SQLite | extended code `SQLITE_CONSTRAINT_UNIQUE` (2067), `_PRIMARYKEY` (1555), `_FOREIGNKEY` (787) | `Conflict` | no |
| SQLite | `SQLITE_BUSY` (5), `SQLITE_LOCKED` (6) | `Unavailable` | yes |
| mongo `Write(WriteError { code: 11000 })`, `BulkWrite` with 11000 | duplicate key | `Conflict { constraint: index name }` | no |
| mongo `ServerSelection`, `Io`, `ConnectionPoolCleared`, label `RetryableWriteError` / `TransientTransactionError` | | `Unavailable` | yes |
| mongo `Authentication`, `InvalidArgument` (bad URI) | | `Config` | no |
| mongo anything else | | `Other` | no |

- `is_retryable()` is `true` only for `Unavailable`. Not-null (23502) and check (23514) violations stay `Other` → 500 as the spec states; slam's 400 mapping for them is noted as a possible later `Invalid` variant, not added now.
- `ApiError` mapping: Conflict → 409 `conflict`, NotFound → 404 `not_found`, InvalidCursor → 400 `invalid_cursor`, Unavailable → 503 `unavailable`, Config/MigrationDrift/Other → 500 `internal` via `ApiError::internal(cause)` (logged once, hidden).

## R8. Keyset paging cursor encoding
- **Decision**: `Cursor(String)` is `base64url` (no padding) of `0x01 || serde_json::to_vec(&keyset)` where the keyset is the adopter's `Keyset` type (a tuple/struct of the sort columns, last element must be a unique tiebreaker such as `id`). `Cursor::decode::<K>()` fails with `StoreError::InvalidCursor` on bad base64, unknown version byte, JSON error or type mismatch. `Limit::clamp(requested, default 100, max configured)`. `Page::from_rows(rows, limit)` expects `limit + 1` rows fetched, truncates, and sets `next_cursor` from the last returned row's keyset. `paging::fetch_page` in the Postgres crate appends `WHERE (col1, col2) > ($1, $2) ORDER BY col1, col2 LIMIT $3` using `QueryBuilder`.
- **Rationale**: Opaque to clients, debuggable by developers (base64 of JSON), no secret needed; tampering yields either a parse failure (400) or a different valid position, which is harmless because authorisation is applied to the query not the cursor. An HMAC was rejected: it needs a key and buys nothing for keyset positions.
- **Alternatives**: `postcard` (smaller, opaque, extra dep); offset paging (unstable across inserts, the reason slam wrote `cursor.rs`).

## R9. MS1 seal header, AAD and rotation
- **Decision**: Blob = `"MS1"(3) || key_version u16 BE (2) || wrap_nonce (24) || wrapped_dk (48 = 32 key + 16 tag) || nonce (24) || ct (len + 16)`; header is 101 bytes; minimum blob 117 bytes. Data key is 32 random bytes per `seal` call. Two AADs: `aad_wrap = canon(binding) || "MS1" || key_version BE` for wrapping the data key; `aad_data = canon(binding) || "MS1"` for the payload. `canon(binding)` is length-prefixed fields (see [contracts/seal-format.md](contracts/seal-format.md)). `rewrap(binding, blob)` unwraps the data key with the old version, re-wraps under the primary with a fresh `wrap_nonce`, rewrites bytes 3..77 and leaves `nonce || ct` untouched, so rotation is O(1) regardless of payload size.
- **Rationale**: Binding in both AADs stops transplanting a wrapped key or a payload between records; keeping `wrapped_dk` out of `aad_data` is what makes cheap rewrap possible. `key_version` in `aad_wrap` prevents downgrade to a retired key's wrapping.
- **Legacy readers**: feature `legacy` reads finops `0x01 || nonce(24) || ct` (caller supplies its own AAD bytes) and fathom `"KS1" || wrap_nonce || wrapped_dk || nonce || ct`; feature `unbound-aad` reads viki `v1:<b64 nonce>:<b64 ct>` with empty AAD and emits one `warn!` at builder time. None of them is ever written.
- **Key files**: 32 raw bytes or 64 hex chars (+ optional trailing newline); mode must have no group/other bits (0400 or 0600) unless `allow_permissive_mode`; `MASTER_KEY[_FILE|_BASE64]` resolved through `mbr-config::env`; `MASTER_KEY_VERSION` (default 1) and retired `MASTER_KEY_V<n>` for `KeyRing::from_env` (assumption: spec does not name the retired-key variables).

## R10. Cache key namespacing
- **Decision**: `KeyNamespace::new(service)` validated as `[a-z0-9-]{1,32}`; full keys are `<service>:<area>:<id>` where `area` is `[a-z0-9_-]{1,32}` and `id` is any non-empty string without whitespace or control characters. Locks use area `lock`, queues area `queue`, cache-aside values the adopter's area. `RedisCache::area("session")` returns a cheap `Clone` handle with the prefix baked in; `MemoryCache` applies the same formatting so conformance tests see identical keys. Lock token is 16 random bytes hex; unlock is a `SCRIPT` compare-and-delete.
- **Rationale**: Matches viki's `viki:<area>:<sub>:<id>` while making the service prefix mandatory so two services on one Redis never collide.

## R11. Redis connection handling
- **Decision**: One `redis::aio::ConnectionManager` per `RedisCache`, created in `RedisCache::builder(service).connect(config)`, with exponential reconnect (factor 2, max 5 s) and `response_timeout` 2 s; `RedisCache` is `Clone` (manager is internally `Arc`). `degrade_on_error: bool` (runtime) turns `get`/`set`/`delete` errors into `Ok(None)`/`Ok(())` with a `warn!`; `try_lock` and `queue_*` always surface errors because silently skipping them changes semantics. Health is `PING` with a 1 s timeout → `Up` or `Degraded("redis: unreachable")`.

## R12. Testing strategy and container gating
- **Decision**: Conformance suites are macros in `mbr-store-testkit` that expand to one `#[tokio::test]` per case so failures are individually named; each also exists as an `async fn *_suite(factory)` for use inside a single container-backed test. Container tests compile only with `--features integration`, are `#[ignore]`, and use `testcontainers` 0.25 + `testcontainers-modules` (`postgres`, `mongo`, `redis`, `minio`). `make test-integration` runs `cargo test --workspace --all-features -- --ignored`. `#[sqlx::test]` is re-exported for adopters but not used in this repo because it reads `DATABASE_URL` from the environment and cannot be pointed at a container without `set_var`. SQLite (`sqlite` feature) gives offline coverage for migrate, drift, classify and paging.

## R13. Filesystem blob metadata and etags
- **Decision**: `FsBlobStore` writes data to `<root>/<key>` and an optional sidecar `<root>/<key>.mbrmeta` (JSON: `content_type`, `cache_control`) written atomically *before* the data file is renamed into place; a missing sidecar means `content_type: None`. `etag` is `"<size hex>-<mtime_ns hex>"` (weak etag). `digest` feature adds `sha256_file`/`blake3_file` and `content_key(prefix, digest)` for content-addressed layouts; it does not change the etag. Keys map to paths segment by segment after `BlobKey` validation (no `..`, no leading `/`, no empty segment, no NUL); the resolved path is canonicalised and must start with the canonical root.

## R14. Multipart threshold and streaming body
- **Decision**: `Body` is `enum { Bytes(Bytes), Stream { stream: BoxStream<'static, io::Result<Bytes>>, size_hint: Option<u64> } }`. S3 uses a single `put` for bodies ≤ 16 MiB (known size) and `WriteMultipart` with 8 MiB parts and 4 parts in flight otherwise or when the size is unknown; the resulting etag is S3's multipart etag and `head` is used by the conformance suite to compare sizes, not etags.
