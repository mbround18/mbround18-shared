# Feature Specification: Storage, Blobs, Sealing and Cache

**Feature Branch**: `007-storage`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "Postgres (sqlx) pool/migrate/health/error-classification/paging/locks, Mongo store shape, BlobStore core + S3 + filesystem adapters, XChaCha20 envelope sealing, Redis cache, storage testkit with testcontainers"

**Research**: `docs/research/02-storage-messaging-patterns.md` §1–§5, §7–§8

## Context

Six sibling repos (slam-usa, finops, fathom, gh-audit, offroad, nats-map) each carry their own sqlx pool builder, with sqlx pinned at 0.9 in five of them and 0.8 in slam-usa. The owner/app role split (`migrate` as owner over one connection, serve with `after_connect SET ROLE`) is written twice (finops `crates/finops-store`, fathom `apps/keel/server/src/db.rs`); SQLSTATE-to-HTTP error classification is written three times (slam `api_error`, finops `store_error`, nats-map `db_err`); the `build.rs` that re-runs on `migrations/` changes exists in 13 copies; the "migrate up to version N" test helper in 4; the `SELECT 1` readiness ping in 3. XChaCha20-Poly1305 at-rest encryption is implemented three ways (finops `finops-crypto` with record-binding AAD, fathom `seal.rs` with envelope-wrapped data keys, viki `security.rs` with no AAD, pasted twice). Object storage has two S3 clients (slam `libs/objectstore` on rusty-s3, ~3.2k lines; offroad `showcase-object-store` on `object_store`) and four copies of atomic temp-then-rename file writes. viki opens a fresh Redis `Client` per request in three places despite holding a `ConnectionManager` in app state. This feature collapses all of it into one Postgres adapter, one Mongo adapter, one blob core with two adapters, one sealing crate, one Redis cache adapter, and a testkit that proves every adapter against the same suites.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service author connects, migrates and health-checks Postgres in one call (Priority: P1)

A service author depends on `mbr-store-postgres`, passes the `DatabaseConfig` produced by `DatabaseArgs` (feature 002), and gets a pool with sane limits, migrations applied by an owner connection, a serving pool that runs as the application role, and a `HealthCheck` (feature 003) ready to be mounted on `/readyz`. Database errors surfacing from handlers are already classified into `ApiError` with the right status.

**Why this priority**: Every deployed service has a Postgres store; this is the second-ranked win in the research after the NATS consumer loop and unblocks feature 008's outbox relay.

**Independent Test**: `apps/example-service` replaces its hand-written `db.rs` with `PgStore::connect(cfg).await?` + `store.migrate().await?`; `#[sqlx::test]` suites in this repo pass; against a local Postgres the pool reports ready and a duplicate insert maps to HTTP 409.

**Acceptance Scenarios**:

1. **Given** a `DatabaseConfig` with `url`, optional `owner_url`, optional `app_role`, **When** `PgStore::connect` runs, **Then** migrations run on a single owner connection, the serving pool is created with `max_connections` (default 10), `acquire_timeout` (default 5s) and `after_connect` issuing `SET ROLE <app_role>` when configured, and no connection string ever appears in an error or log.
2. **Given** an insert that violates a unique constraint, **When** the error passes through `classify`, **Then** it is `StoreError::Conflict` and `ApiError::from` yields status 409 with code `conflict`; a foreign-key violation (23503) also yields `Conflict`; a `RowNotFound` yields `NotFound` → 404; a pool timeout or connection error yields `Unavailable` → 503; everything else is `Other` → 500 with the cause logged and hidden.
3. **Given** the pool is reachable, **When** `ready_check` runs, **Then** it issues `SELECT 1` inside a 2s timeout and reports healthy; when unreachable it reports unhealthy with reason `postgres: <kind>` without the URL.
4. **Given** a crate with a `migrations/` directory, **When** the author adds `mbr_store_postgres::migrations_build_script!()` to `build.rs` and `static MIGRATOR: Migrator = mbr_store_postgres::migrate!()` in `lib.rs`, **Then** cargo re-runs the build on migration changes and the embedded migrator is available to both `migrate()` and `#[sqlx::test(migrator = "MIGRATOR")]`.

---

### User Story 2 - Service author pages, locks and claims jobs without rewriting SQL helpers (Priority: P2)

Keyset cursor pagination (slam `libs/store/src/cursor.rs`), a transaction-scoped advisory lock (finops `lock_household`), and a `FOR UPDATE SKIP LOCKED` job-claim helper (finops `jobs.rs:189`) ship as small, typed helpers over `sqlx` rather than a trait, per the constitution's database exception.

**Why this priority**: Each exists once today but is reimplemented whenever a new service needs a list endpoint or a job queue; cheap to deliver on top of US1.

**Independent Test**: Conformance tests in `mbr-store-testkit` page a 250-row table in pages of 100 with stable ordering across inserts, verify two tasks contending for one advisory lock serialise, and verify 4 concurrent claimers of a 10-job queue never claim the same job twice.

**Acceptance Scenarios**:

1. **Given** a request with `?limit=50&cursor=<opaque>`, **When** `Cursor::decode` and `Page::from_rows` are used, **Then** the cursor is an opaque base64url string encoding the sort key tuple, the page returns `items`, `next_cursor: Option<String>`, and a tampered cursor returns `StoreError::InvalidCursor` → 400.
2. **Given** `advisory_lock(&mut tx, key)`, **When** two transactions call it with the same `i64` key, **Then** the second blocks until the first commits, and the lock is released by commit or rollback (`pg_advisory_xact_lock`).
3. **Given** `claim_next(&pool, table, ...)`, **When** several workers claim concurrently, **Then** each row is handed to exactly one worker via `FOR UPDATE SKIP LOCKED` and a `JobQueue` port with a `MemoryJobQueue` implementation lets the worker loop be tested without Postgres.

---

### User Story 3 - Service author stores files behind one `BlobStore` and swaps S3 for disk in tests (Priority: P2)

An author writes against `mbr-blob-core::BlobStore` (put/get/head/delete/list) and chooses `mbr-blob-s3` in production, `mbr-blob-fs` for single-node deployments, or the in-memory store in tests. Presigned uploads are an optional capability trait that only S3 implements.

**Why this priority**: Two S3 clients and four atomic-write copies exist today; slam's upload flow and offroad's media cache both depend on this shape.

**Independent Test**: The `BlobStore` conformance suite from `mbr-store-testkit` passes against memory, fs and S3 (MinIO testcontainer behind `integration`).

**Acceptance Scenarios**:

1. **Given** a 100 MiB body streamed into `put`, **When** the S3 adapter receives it, **Then** it uses multipart upload with 8 MiB parts and the resulting object `head` reports the same size and content type.
2. **Given** `mbr-blob-fs` in write-once mode, **When** `put` is called for an existing key, **Then** it fails with `BlobError::AlreadyExists`; **When** called for a new key, **Then** the file is written to a sibling temp path, fsynced, and renamed into place with mode 0600 in a 0700 directory, so a crash never leaves a partial object visible.
3. **Given** `S3Config` from env (`S3_ENDPOINT`, `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY[_FILE]`, `S3_REGION`, `S3_PUBLIC_ENDPOINT`), **When** `ensure_bucket` runs at startup, **Then** the bucket exists (created if allowed) and the optional CORS rule set is applied idempotently.
4. **Given** a store that implements `Presign`, **When** `presign_put(key, ttl)` is called, **Then** the URL is signed for the public endpoint and never included in any error message produced by the adapter.

---

### User Story 4 - Service author encrypts records at rest with bound AAD and rotatable keys (Priority: P2)

An author seals a plaintext with `mbr-seal` and a `RecordBinding` (table, id, tenant, schema version); the ciphertext carries a versioned header, a per-item data key wrapped by a master key loaded from a 0400 file, and cannot be decrypted under a different binding. Plaintext lives in `Zeroizing` buffers. A no-AAD mode exists only for migrating viki data and is off by default.

**Why this priority**: Three incompatible implementations today, one of them with no AAD; the cost of getting crypto wrong is high and the surface is small.

**Independent Test**: Known-answer tests for the header layout; round-trip and cross-binding-rejection tests; a rotation test that re-wraps data keys from master key v1 to v2 while reading both.

**Acceptance Scenarios**:

1. **Given** a `Sealer` with master key v1, **When** `seal(binding, plaintext)` runs, **Then** output is `"MS1" || key_version(u16) || wrap_nonce(24) || wrapped_dk(48) || nonce(24) || ct`, and `open` with a binding differing in any field fails with `SealError::Tampered`.
2. **Given** a master key file, **When** its mode is not 0400 or 0600, **Then** `MasterKey::from_file` refuses to load with `SealError::InsecureKeyFile` (configurable to warn only via `allow_permissive_mode`).
3. **Given** a `Sealer` with keys v1 and v2 (v2 primary), **When** `open` receives a v1 blob, **Then** it decrypts and `rewrap` produces a v2 blob with the same data key and plaintext.
4. **Given** `SealerBuilder::unbound_aad()`, **When** used, **Then** it requires the feature `unbound-aad` and emits a `tracing` warning once at construction.

---

### User Story 5 - Service author caches and coordinates through one shared Redis client (Priority: P3)

An author holds a single `RedisCache` (wrapping one `ConnectionManager`) in app state and uses `get_or_compute`, `try_lock` (`SET NX EX`) and a list-backed queue; health reports degraded rather than failing readiness when Redis is down. An in-memory `Cache` adapter with an injected `Clock` makes TTL behaviour testable.

**Why this priority**: Fixes a real bug in viki (per-request `Client::open`); low complexity; only viki uses Redis today.

**Independent Test**: The `Cache` conformance suite passes against the memory adapter and a Redis testcontainer; an expired key is a miss when the fake clock advances.

**Acceptance Scenarios**:

1. **Given** a missing key, **When** `get_or_compute(key, ttl, f)` runs concurrently from 10 tasks, **Then** `f` runs once per process (guarded by `try_lock`) and all tasks receive the value.
2. **Given** Redis is unreachable, **When** the `HealthCheck` runs, **Then** it reports `Degraded` with reason `redis: unreachable`, and `get` returns `Ok(None)` instead of an error when `degrade_on_error` is set.
3. **Given** a `MongoStores::connect(uri)` (`mbr-store-mongo`), **When** the server is down, **Then** connect fails within 5s server-selection timeout; **When** up, **Then** declared indexes including TTL indexes are created idempotently at startup.

---

### User Story 6 - Diesel and LISTEN/NOTIFY users keep working and are not blocked (Priority: P3)

viki and lyre use Diesel with r2d2 pools and a raw `tokio_postgres` LISTEN/NOTIFY loop. This feature does not port them; it must not make adopting the other crates (seal, cache, blob) harder for a Diesel repo.

**Why this priority**: Explicit scope boundary; avoids a hidden migration decision.

**Independent Test**: `mbr-seal`, `mbr-cache-redis` and `mbr-blob-*` compile with `default-features = false` and no `sqlx` in the dependency tree.

**Acceptance Scenarios**:

1. **Given** a Diesel-based repo, **When** it adds `mbr-seal` and `mbr-blob-fs`, **Then** neither pulls `sqlx` or `tokio-postgres`.
2. **Given** a future `mbr-store-postgres` `listen` feature, **When** proposed, **Then** it lands as a separate spec referencing viki `notify.rs` and lyre `listener.rs`; this spec records it as deferred.

---

### Edge Cases

- `owner_url` is unset: migrations run on the serving pool's first connection before `SET ROLE` is applied; a warning is logged in non-dev environments.
- `SET ROLE` fails (role does not exist): `connect` fails fast with `StoreError::Other` naming the role but not the URL.
- Migration checksum mismatch (edited applied migration): `migrate()` fails with `StoreError::MigrationDrift { version }` and does not apply later migrations.
- `sqlite` feature enabled alongside `postgres`: `PgStore` and `SqliteStore` are distinct types; `classify` maps SQLite constraint errors (`SQLITE_CONSTRAINT_UNIQUE`/`_FOREIGNKEY`) to `Conflict` as well.
- Blob key contains `..` or a leading `/`: `mbr-blob-fs` rejects it with `BlobError::InvalidKey` before touching the filesystem.
- S3 bucket name longer than 63 chars or with a prefix: `BucketPrefix` validates at construction (slam's rule) and `PrefixStore` wrapping rewrites keys.
- `object_store` returns `NotFound` on `head`: mapped to `Ok(None)`, not an error.
- Master key file is readable but empty or wrong length: `SealError::InvalidKeyMaterial`; the error never echoes bytes.
- Redis `SET NX EX` lock holder crashes: TTL expiry releases it; `unlock` uses a compare-and-delete script so a late holder cannot delete a newer lock.
- Mongo URI without a database path: `connect` fails with `StoreError::Config("database missing from URI")`.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-store-postgres` MUST depend on `sqlx = "0.9"` with features `runtime-tokio`, `tls-rustls`, `postgres`, `migrate`, `chrono`, `uuid`, re-export `sqlx` and the `#[sqlx::test]` macro, and declare `openssl` banned (feature 001 `deny.toml`).
- **FR-002**: `mbr-store-postgres::PgStore::connect(DatabaseConfig) -> Result<PgStore>` MUST accept the `DatabaseConfig` type from feature 002 (`url: SecretString`, `owner_url: Option<SecretString>`, `app_role: Option<String>`, `max_connections`, `min_connections`, `acquire_timeout`, `idle_timeout`, `statement_timeout`), build the pool with `PgPoolOptions`, and apply `after_connect` `SET ROLE` and `SET statement_timeout` when configured.
- **FR-003**: `PgStore::migrate(&self)` MUST run the embedded `Migrator` over one connection from `owner_url` (or the serving pool when absent) and return `StoreError::MigrationDrift` on checksum mismatch. `PgStore::migrate_to(version)` MUST be available behind `cfg(any(test, feature = "testkit"))` for "migrate-through-version-N" tests.
- **FR-004**: The crate MUST export `migrations_build_script!()` (emits `cargo:rerun-if-changed=migrations`) and `migrate!()` (wraps `sqlx::migrate!("./migrations")`) so adopters delete their `build.rs` body.
- **FR-005**: `StoreError` MUST be a `#[non_exhaustive]` `thiserror` enum with variants `Conflict { constraint: Option<String> }`, `NotFound`, `Unavailable`, `InvalidCursor`, `MigrationDrift { version: i64 }`, `Config(String)`, `Other(#[source] BoxError)`, and `classify(sqlx::Error) -> StoreError` MUST map SQLSTATE 23505 and 23503 to `Conflict`, `RowNotFound` to `NotFound`, `PoolTimedOut`/`PoolClosed`/`Io`/`Tls` to `Unavailable`. A `From<StoreError> for ApiError` (feature 003) MUST map Conflict → 409 `conflict`, NotFound → 404 `not_found`, InvalidCursor → 400 `invalid_cursor`, Unavailable → 503 `unavailable`, others → 500 `internal` with the cause logged and hidden.
- **FR-006**: `PgStore` MUST implement `HealthCheck` (feature 003) via `SELECT 1` with a 2s timeout and MUST emit a `tracing` span `db.ready_check` with `db.system = "postgresql"`; the `Debug` impl of `PgStore` and `DatabaseConfig` MUST redact URLs.
- **FR-007**: The crate MUST provide `cursor::{Cursor, Page<T>, Keyset}` for keyset pagination (opaque base64url cursor over a sort tuple, `limit` clamped to a configured max, default 100), `lock::advisory_xact_lock(&mut PgConnection, i64)`, and `jobs::{JobQueue, PgJobQueue, MemoryJobQueue}` where `PgJobQueue::claim_next` uses `FOR UPDATE SKIP LOCKED` and `JobQueue` is an RPITIT trait with `claim`, `complete`, `fail(backoff)`.
- **FR-008**: A `testkit` feature MUST provide `SchemaHarness` creating a per-test schema and setting `search_path` (fathom pattern) for suites that cannot use `#[sqlx::test]` databases.
- **FR-009**: A `sqlite` feature MUST provide `SqliteStore::connect(path | ":memory:")` with WAL mode, `in_memory()` with a single connection (nats-map pattern), the same `migrate()` and `classify` surface, and `HealthCheck`.
- **FR-010**: `mbr-store-mongo` MUST provide `MongoStores::connect(uri: SecretString)` with 5s `server_selection_timeout`, database name from the URI, `ensure_indexes(&[IndexSpec])` idempotently including TTL (`expire_after`), a `HealthCheck` via `ping`, a `clap` arg struct `MongoArgs` reading `MONGODB_URI[_FILE]`, and `tracing` spans with `db.system = "mongodb"`. Collections MUST be exposed through RPITIT port traits with `mem` fakes.
- **FR-011**: `mbr-blob-core` MUST define `BlobStore` (RPITIT, `Send`): `put(key, Body, PutOptions{content_type, cache_control, if_none_match})`, `get(key) -> Option<Blob>`, `get_range`, `head(key) -> Option<BlobMeta{size, etag, content_type, last_modified}>`, `delete`, `list(prefix, continuation) -> ListPage`, `copy`, `delete_prefix`; `Presign` (`presign_get`, `presign_put`, `upload_ticket`) as a separate capability trait; `BlobError` (`NotFound`, `AlreadyExists`, `InvalidKey`, `TooLarge`, `Unavailable`, `Other`) `#[non_exhaustive]`; an `InMemoryBlobStore` under feature `mem`; `BlobKey` newtype rejecting empty, `..` segments and leading `/`.
- **FR-012**: `mbr-blob-s3` MUST implement `BlobStore` and `Presign` on `object_store = "0.14"` (`aws` feature) with multipart (8 MiB parts) for bodies over 16 MiB, `S3Config::from_env` (`S3_*` names in US3), `ensure_bucket(create: bool)`, `apply_cors(&[CorsRule])`, `PrefixStore` wrapping, `BucketPrefix` 63-char validation, and MUST strip query strings from presigned URLs before they enter any error. `object_store` is chosen over rusty-s3 because it is actively maintained, offers local/memory/GCS/Azure backends behind the same API, and already runs in offroad.
- **FR-013**: `mbr-blob-fs` MUST implement `BlobStore` over a root directory with atomic temp+fsync+rename writes, directory mode 0700 and file mode 0600 by default, an optional `write_once` mode (`create_new` semantics), key-to-path mapping that cannot escape the root, and sha256 or blake3 digest helpers (`digest` feature) for content-addressed keys.
- **FR-014**: `mbr-seal` MUST implement XChaCha20-Poly1305 (`chacha20poly1305 = "0.11"`) envelope encryption: `Sealer::seal(&RecordBinding, &[u8]) -> Vec<u8>`, `open(&RecordBinding, &[u8]) -> Zeroizing<Vec<u8>>`, header `"MS1" || key_version u16 BE || wrap_nonce 24 || wrapped_dk 48 || nonce 24 || ct`, `RecordBinding { table: &str, id: &str, tenant: Option<&str>, schema_version: u32 }` serialised canonically as AAD, `MasterKey::from_file(path)` enforcing mode 0400/0600, `from_env("MASTER_KEY[_FILE]")`, a `KeyRing` of versioned master keys with one primary, `rewrap`, and an injectable `RandomSource`.
- **FR-015**: `mbr-seal` MUST expose `Legacy::viki_v1` (`v1:<b64 nonce>:<b64 ct>`, no AAD) only behind feature `unbound-aad`, documented as migration-only, and the `Sealer` MUST never produce new blobs in that format.
- **FR-016**: `mbr-cache-redis` MUST provide `Cache` (core trait in `mbr-cache-redis::core`, RPITIT): `get<T: DeserializeOwned>`, `set(key, value, ttl)`, `delete`, `get_or_compute(key, ttl, f)`, `try_lock(key, ttl) -> Option<LockGuard>`, `queue_push`/`queue_pop(timeout)`; `RedisCache` over one `redis::aio::ConnectionManager` (`redis = "1"`) built from `REDIS_URL[_FILE]`, key namespace `<service>:<area>:<id>`, `HealthCheck` reporting `Degraded` on `PING` failure, and `MemoryCache` with injected `Clock` (feature 003) under feature `mem`.
- **FR-017**: `mbr-store-testkit` MUST export generic conformance suites `blob_store_suite(store)`, `cache_suite(cache, clock)`, `kv_suite(kv)` and `job_queue_suite(queue)`, each invoked by every adapter's tests, and `containers::{postgres, mongo, redis, minio}` helpers (`testcontainers`) behind feature `integration` and `#[ignore]`.
- **FR-018**: Every adapter crate MUST emit `tracing` spans per operation with `db.system`/`rpc.system` attributes, implement `HealthCheck`, redact secrets in `Debug`, use `#![forbid(unsafe_code)]`, and expose an `llms.md` fragment (feature 001).
- **FR-019**: Default features of every crate in this feature MUST be empty except `mbr-store-postgres` (`postgres`); `mem`, `sqlite`, `integration`, `testkit`, `digest`, `unbound-aad` are opt-in.

### Key Entities

- **PgStore / SqliteStore**: owns a pool, a migrator and a `DatabaseConfig`; implements `HealthCheck`; hands out `sqlx` connections and transactions directly.
- **StoreError**: the single classification of database failures consumed by `ApiError`.
- **Cursor / Page**: opaque keyset position and one page of results with `next_cursor`.
- **JobQueue**: port for claim/complete/fail over a jobs table; `PgJobQueue` and `MemoryJobQueue`.
- **BlobStore / Presign / BlobMeta / BlobKey**: the blob core contract, its optional presign capability, metadata and validated key.
- **Sealer / KeyRing / MasterKey / RecordBinding**: envelope encryption with versioned master keys and canonical AAD.
- **Cache / RedisCache / MemoryCache / LockGuard**: cache-aside, lock and queue operations over one shared connection.
- **MongoStores / IndexSpec**: connected Mongo database and its idempotent index declarations.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: slam `libs/store`, finops `finops-store` connect/migrate/error code and fathom `db.rs` can each be replaced by `mbr-store-postgres` with a diff that only deletes code and changes imports; the 13 `build.rs` copies become one macro line each.
- **SC-002**: All `BlobStore`, `Cache`, `kv` and `JobQueue` conformance suites pass against every adapter (memory, fs, S3/MinIO, Redis, Postgres) in CI; the container-backed runs pass under `--features integration` locally.
- **SC-003**: `cargo test --workspace --all-features` passes offline with no container running (integration tests are `#[ignore]`).
- **SC-004**: `mbr-seal` round-trips 10 MiB of plaintext in under 100 ms on CI hardware and rejects every tampered-binding vector in the known-answer suite.
- **SC-005**: A viki-style adopter of `mbr-cache-redis` opens exactly one Redis connection manager per process, verified by a test counting `CLIENT LIST` entries against the Redis testcontainer.
- **SC-006**: The sqlx and chacha20poly1305 version skew in the research is settled: every sibling repo that adopts these crates lands on sqlx 0.9 and chacha20poly1305 0.11.

## Assumptions

- `DatabaseConfig`/`DatabaseArgs` (with `DATABASE_URL`, `DATABASE_OWNER_URL`, `DATABASE_APP_ROLE`, `*_FILE` variants) are defined in feature 002 and this crate only consumes them.
- `ApiError { status, code, message }`, `HealthCheck`, `Clock` and the testkit conventions are defined in feature 003; tracing initialisation is feature 004.
- Diesel, r2d2 and Postgres LISTEN/NOTIFY are out of scope (US6); viki and lyre continue on their current stores until a later spec.
- `object_store` 0.14 is the only S3 client; slam's rusty-s3 code is retired on adoption rather than wrapped. [NEEDS CLARIFICATION: slam's `upload_ticket` presign flow relies on rusty-s3 POST-policy semantics; if `object_store` presigned PUT is not acceptable for browser uploads, a thin rusty-s3 presign-only module is the fallback.]
- The `MS1` header is a new format; migration helpers read finops `version(1)||nonce||ct` and fathom `KS1` blobs behind a `legacy` feature but never write them.
- Mongo adoption is limited to bopomofo and slam devbot; the Mongo adapter stays minimal (connect, indexes, health, port/fake pattern) and does not attempt a generic repository.
