# Tasks: Storage, Blobs, Sealing and Cache

**Input**: Design documents from `/specs/007-storage/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/; features 001 (workspace, llms), 002 (`mbr-config`), 003 (`mbr-errors`, `mbr-health`, `mbr-testkit`) merged.

**Tests**: Requested by the spec (conformance suites per port, known-answer vectors, TDD). Conformance suites are written before any adapter; container tests are gated behind feature `integration` and `#[ignore]`.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: US1 Postgres connect/migrate/health, US2 paging/locks/jobs, US3 blobs, US4 seal, US5 cache + Mongo, US6 Diesel compatibility

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Add to root `Cargo.toml` `[workspace.dependencies]`: `sqlx = { version = "0.9", default-features = false, features = ["runtime-tokio", "tls-rustls", "macros", "migrate", "chrono", "uuid"] }`, `chrono` (serde), `uuid` (v4, serde), `mongodb = "3"`, `bson` (chrono-0_4, uuid-1), `object_store = { version = "0.14", features = ["aws"] }`, `redis` (tokio-rustls-comp, connection-manager, script; pin current 1.x line per research R11), `chacha20poly1305`, `zeroize` (derive), `secrecy` (serde), `base64 = "0.22"`, `bytes`, `futures`, `sha2`, `blake3`, `hex`, `url`, `http`, `tempfile`, `testcontainers = "0.25"`, `testcontainers-modules` (postgres, mongo, redis, minio), `aws-sigv4`, `reqwest` (rustls-tls, no default), `quick-xml`
- [x] T002 [P] Create crate skeletons (`Cargo.toml` with workspace-inherited fields, `lints.workspace = true`, `publish = true`, empty feature lists per plan; `src/lib.rs` with `#![forbid(unsafe_code)]` + crate doc stub; `README.md` stub) for `crates/mbr-store-core`, `crates/mbr-store-postgres`, `crates/mbr-store-mongo`, `crates/mbr-blob-core`, `crates/mbr-blob-s3`, `crates/mbr-blob-fs`, `crates/mbr-seal`, `crates/mbr-cache-redis`, `crates/mbr-store-testkit`; confirm `cargo build --workspace` is green
- [x] T003 [P] Add `test-integration` target to `Makefile` (`cargo test --workspace --all-features -- --ignored --test-threads=4`, `## ` help annotation) and document it in `CONTRIBUTING.md`; update `specs/001-workspace-foundation/contracts/makefile-targets.md` table with the new row
- [x] T004 [P] Verify `deny.toml` bans still hold with the new dependency set (`cargo deny check` — `openssl`, `native-tls` absent; add `aws-lc-sys`/`ring` duplicates to `skip` only if `multiple-versions` warns)

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Driver-free core types and the conformance suites every adapter is tested against.

- [ ] T005 Implement `crates/mbr-store-core/src/error.rs`: `StoreError` enum, `BoxError`, `Result`, `code()`, `is_retryable()`, `From<StoreError> for mbr_errors::ApiError` per `contracts/error-classification.md`; unit tests for every variant's status/code in the same file
- [ ] T006 [P] Write failing tests `crates/mbr-store-core/tests/cursor.rs` (encode/decode roundtrip for tuple and struct keysets, bad base64 / wrong version byte / type mismatch → `InvalidCursor`, `Limit::clamp` default 100 and max, `Page::from_rows` with limit+1 rows sets `next_cursor`, with ≤ limit rows sets `None`)
- [ ] T007 Implement `crates/mbr-store-core/src/cursor.rs` (`Cursor`, `Keyset`, `Limit`, `Page`) per research R8 until T006 passes
- [ ] T008 [P] Implement `crates/mbr-store-core/src/jobs.rs`: `JobId`, `Job<P>`, `Backoff` (+ `delay(attempts)` unit test), `JobQueue` RPITIT trait; `MemoryJobQueue<P, C: Clock>` behind feature `mem` (lease expiry via `Clock`)
- [ ] T009 [P] Implement `crates/mbr-store-core/src/kv.rs`: `KvEntry`, `KvStore` RPITIT trait; `MemoryKv<V, C: Clock>` behind `mem` (TTL via `Clock`, `list_prefix` uses `Cursor` over the key)
- [ ] T010 [P] Implement `crates/mbr-blob-core/src/key.rs` (`BlobKey` validation rules from `contracts/blob-store.md`, unit tests for every rejection), `src/types.rs` (`Body`, `Blob`, `BlobMeta`, `PutOptions`, `ListPage`), `src/store.rs` (`BlobStore`, `Presign`, `UploadConstraints`, `UploadTicket`, `DynBlobStore` boxed wrapper + blanket impl), `src/error.rs` (`BlobError`, `is_retryable`, `scrub_url`, `From<BlobError> for ApiError` behind feature `errors`), `src/prefix.rs` (`Prefixed<S>`)
- [ ] T011 [P] Implement `crates/mbr-cache-redis/src/core.rs` (`KeyNamespace` validation + `key(area, id)` unit tests, `LockGuard`, `Cache` RPITIT trait) and `src/error.rs` (`CacheError`, `From<CacheError> for ApiError` behind `errors`); crate compiles with no features and no `redis` in the tree
- [ ] T012 Implement `crates/mbr-store-testkit/src/blob.rs`: `blob_store_conformance!` + `presign_conformance!` macros and `blob_store_suite` fn with the cases listed in `contracts/testkit.md`; `src/lib.rs` re-exports `FakeClock`, `FakeRandom`, `bytes(n, seed)`, `stream_of`
- [ ] T013 [P] Implement `crates/mbr-store-testkit/src/cache.rs`: `cache_conformance!` + `cache_suite` (cases per contract; TTL case takes the `FakeClock` from the factory tuple, falls back to a ≤ 1.5 s real wait when the factory returns `None` clock)
- [ ] T014 [P] Implement `crates/mbr-store-testkit/src/kv.rs`: `kv_conformance!` + `kv_suite`
- [ ] T015 [P] Implement `crates/mbr-store-testkit/src/jobs.rs`: `job_queue_conformance!` + `job_queue_suite` (concurrent claimers case with `tokio::task::JoinSet`)
- [ ] T016 Implement `crates/mbr-blob-core/src/mem.rs` `MemoryBlobStore` (+ `Presign` returning `memory://` URLs) behind `mem`; add `crates/mbr-blob-core/tests/mem_conformance.rs` invoking `blob_store_conformance!` and `presign_conformance!`; both green
- [ ] T017 [P] Add `crates/mbr-store-core/tests/mem_jobs.rs` and `tests/mem_kv.rs` invoking `job_queue_conformance!` / `kv_conformance!` against `MemoryJobQueue` / `MemoryKv`; green (fix core fakes, not the suites, when they disagree with the contract)
- [ ] T018 [P] Implement `crates/mbr-cache-redis/src/mem.rs` `MemoryCache<C: Clock>` behind `mem` (TTL via clock, `get_or_compute` single-flight via in-process lock, `Notify`-based queue); add `crates/mbr-cache-redis/tests/mem_conformance.rs` with `cache_conformance!`; green
- [ ] T019 Implement `crates/mbr-store-testkit/src/containers.rs` behind `integration`: `postgres()` (creates `app` role + grants), `mongo()`, `redis()`, `minio()` returning `SecretString` URLs; `OnceCell` reuse per binary

**Checkpoint**: `cargo test --workspace --all-features` green offline with four conformance suites passing against memory adapters; no adapter code yet.

---

## Phase 3: User Story 1 - Connect, migrate and health-check Postgres (Priority: P1) 🎯 MVP

**Goal**: `PgStore::connect(cfg)` with owner/app role split, embedded migrator macros, classification and `HealthCheck`.

**Independent Test**: `cargo test -p mbr-store-postgres --features sqlite` passes offline (classify, macros, sqlite migrate/drift/health); `cargo test -p mbr-store-postgres --features integration -- --ignored` connects to a Postgres container, applies migrations as owner, serves as `app`, maps a duplicate insert to 409, reports ready, and no test output contains the URL.

### Tests for User Story 1

- [ ] T020 [P] [US1] Write failing `crates/mbr-store-postgres/tests/classify.rs`: fake `sqlx::error::DatabaseError` impl with configurable SQLSTATE/kind/constraint; assert every row of `contracts/error-classification.md` (23505/23503 → Conflict with constraint, 40001 → Unavailable retryable, RowNotFound → NotFound, PoolTimedOut → Unavailable, VersionMismatch → MigrationDrift, Configuration → Config without source text) and the `ApiError` status/code
- [ ] T021 [P] [US1] Write failing `crates/mbr-store-postgres/tests/sqlite_store.rs` (feature `sqlite`) with fixtures in `crates/mbr-store-postgres/tests/migrations/{0001_init.sql,0002_add_col.sql}`: `in_memory()` + `migrate()` applies both; editing an applied migration's checksum → `MigrationDrift { version: 1 }`; `migrate_to(1)` leaves 0002 unapplied; unique violation → `Conflict`; `HealthCheck` is `Up` and named `sqlite`
- [ ] T022 [P] [US1] Write `crates/mbr-store-postgres/tests/pg_integration.rs` (feature `integration`, `#[ignore]`): connect with `owner_url` + `app_role = "app"` → `SELECT current_user` on the pool returns `app`; connect with a non-existent role → `StoreError::Config` whose `Display` contains the role and not the URL; `DatabaseConfig` with `sslmode=disable` on a non-loopback host → `Config` (use `host.invalid`); migrations table owned by owner role; `HealthCheck` `Up`, then stop the container → `Down("postgres: unavailable")`; duplicate insert → `ApiError` 409
- [ ] T023 [P] [US1] Write `crates/mbr-store-postgres/tests/macros.rs`: `trybuild`-free compile test that `migrate!()` expands against `tests/migrations` via `migrate!("tests/migrations")` and `migrations_build_script!()` prints exactly `cargo:rerun-if-changed=migrations` (capture stdout)

### Implementation for User Story 1

- [ ] T024 [US1] Implement `crates/mbr-store-postgres/src/classify.rs` (`classify`, `ResultExt`) until T020 passes; include SQLite extended-code branch behind `cfg(feature = "sqlite")`
- [ ] T025 [P] [US1] Implement `crates/mbr-store-postgres/src/macros.rs` (`migrations_build_script!`, `migrate!`) and re-exports in `src/lib.rs` (`pub use sqlx; pub use sqlx::test;`, `pub use mbr_store_core::*`)
- [ ] T026 [P] [US1] Implement `crates/mbr-store-postgres/src/tls.rs`: parse `PgConnectOptions`, loopback detection, `sslmode` upgrade/rejection per research R4; unit tests with `localhost`, `127.0.0.1`, `[::1]`, `db.internal` × `sslmode` variants × `danger_plaintext`
- [ ] T027 [US1] Implement `crates/mbr-store-postgres/src/options.rs` (`PgStoreBuilder`: `danger_plaintext`, `ready_timeout`, `migrator`, `max_limit`) and `src/pg.rs` (`PgStore`: app_role validation, migrations on a standalone owner connection with `warn!` when `owner_url` unset, `PgPoolOptions` from `DatabaseConfig`, `after_connect` with `set_config('role')` and `set_config('statement_timeout')`, eager acquire, `begin()`, `migrate()`, `migrate_with()`, `migrate_to()` under `cfg(any(test, feature = "testkit"))`, `HealthCheck` with span `db.ready_check`, redacted `Debug`) per `contracts/pg-store.md`
- [ ] T028 [US1] Implement `crates/mbr-store-postgres/src/sqlite.rs` (`SqliteStore::connect(path)` WAL + `foreign_keys=ON`, `in_memory()` single connection, `migrate`, `migrate_to`, `HealthCheck`) until T021 passes
- [ ] T029 [US1] Implement `crates/mbr-store-postgres/src/schema_harness.rs` (`SchemaHarness::new(&PgStore)` creating `mbr_test_<hex>` schema, pool with `after_connect SET search_path`, `Drop` → `DROP SCHEMA ... CASCADE` via `tokio::spawn`) behind feature `testkit`; add an `#[ignore]` case to T022 using it
- [ ] T030 [US1] Run T022 against the container (`make test-integration`), fix until green; grep the captured test output for the password string to prove redaction
- [ ] T031 [US1] Wire `apps/example-service`: `build.rs` with `migrations_build_script!()`, `migrations/0001_init.sql`, `static MIGRATOR`, `PgStore::builder(args.into_config()?).migrator(&MIGRATOR).connect()`, register as hard `HealthCheck`; `cargo run -p example-service -- --help` shows database args; `llms.md` updated

**Checkpoint**: US1 complete; `mbr-store-postgres` adoptable alone.

---

## Phase 4: User Story 2 - Paging, advisory locks and job claims (Priority: P2)

**Goal**: `paging::fetch_page`, `lock::advisory_xact_lock`, `jobs::PgJobQueue` on top of `PgStore`.

**Independent Test**: `job_queue_conformance!` passes against `PgJobQueue` in the Postgres container; two transactions contending for one advisory key serialise; a 250-row table pages in 100/100/50 with stable ordering while rows are inserted between pages.

### Tests for User Story 2

- [ ] T032 [P] [US2] Extend `crates/mbr-store-postgres/tests/pg_integration.rs` with `#[ignore]` cases: `advisory_lock_serialises` (two tasks, shared `Barrier`, observe ordering), `advisory_lock_released_on_rollback`, `fetch_page_stable_under_insert` (250 rows, `(created_at, id)` keyset), `fetch_page_rejects_tampered_cursor`
- [ ] T033 [P] [US2] Add `job_queue_conformance!(|| async { pg_job_queue().await }, ignore)` in `crates/mbr-store-postgres/tests/pg_jobs.rs` (feature `integration`) applying `jobs::JOBS_MIGRATION` to the container
- [ ] T034 [P] [US2] Write `crates/mbr-store-postgres/tests/sqlite_paging.rs` (feature `sqlite`): `fetch_page` over a SQLite table proves the generic SQL path offline (250 rows, three pages, tampered cursor → `InvalidCursor` before any query)

### Implementation for User Story 2

- [ ] T035 [P] [US2] Implement `crates/mbr-store-postgres/src/lock.rs` (`advisory_xact_lock`, `key_for` with sha256 prefix; unit test `key_for` is stable and differs across namespaces) with span `db.advisory_lock`
- [ ] T036 [P] [US2] Implement `crates/mbr-store-postgres/src/paging.rs` (`fetch_page` with `QueryBuilder`, keyset predicate `(cols) > (binds)`, `LIMIT limit + 1`, `Page::from_rows`), span `db.page`; passes T034 then T032
- [ ] T037 [US2] Write `crates/mbr-store-postgres/migrations/0001_mbr_jobs.sql` (table per data-model.md) and implement `crates/mbr-store-postgres/src/jobs.rs` (`PgJobQueue` with table-name validation, `claim` via `FOR UPDATE SKIP LOCKED`, `complete`, `fail`, `enqueue`; spans `db.job_*`) until T033 passes
- [ ] T038 [US2] Document paging/lock/jobs usage in `crates/mbr-store-postgres/README.md` and `llms.md` (`## Features` lists `postgres`, `sqlite`, `testkit`, `integration`)

**Checkpoint**: US1 + US2 complete.

---

## Phase 5: User Story 3 - BlobStore with S3 and filesystem adapters (Priority: P2)

**Goal**: `mbr-blob-fs` (MVP) and `mbr-blob-s3` pass the blob conformance suite; S3 adds `Presign`, multipart, `ensure_bucket`.

**Independent Test**: `cargo test -p mbr-blob-fs` passes offline in a tempdir including write-once and escape cases; `cargo test -p mbr-blob-s3 --features integration,bucket-admin -- --ignored` passes against MinIO including a 20 MiB streamed multipart upload and a presigned PUT performed with `reqwest`.

### Tests for User Story 3

- [ ] T039 [P] [US3] Write `crates/mbr-blob-fs/tests/fs_conformance.rs`: `blob_store_conformance!` on a `tempfile::tempdir()` store plus cases `write_once_rejects_existing`, `partial_write_never_visible` (inject a failing stream mid-way and assert key absent, no `.tmp` left behind), `modes_are_0700_0600` (`cfg(unix)`), `escape_keys_rejected` (`../x`, `a/../../x`, `/etc/passwd`, symlink out of root), `sidecar_meta_roundtrip`, `mbrmeta_key_rejected`
- [ ] T040 [P] [US3] Write `crates/mbr-blob-s3/tests/config.rs`: `S3Config::from_lookup` with a `HashMap` (all `S3_*` names, `_FILE` and `_BASE64` secret variants via `mbr-config`, missing bucket → `Config`), `BucketPrefix::parse` accepts `bucket`, `bucket/prefix`, rejects 64-char names, uppercase, leading `-`, `..`
- [ ] T041 [P] [US3] Write `crates/mbr-blob-s3/tests/minio_integration.rs` (feature `integration`, `#[ignore]`): `blob_store_conformance!(.., ignore)` and `presign_conformance!(.., ignore)` against MinIO; `multipart_20mib_stream_head_size_matches`; `presign_put_upload_via_reqwest_then_head`; `ensure_bucket_create_is_idempotent` and `apply_cors_idempotent` behind `bucket-admin`; `scrubbed_error_has_no_signature`
- [ ] T042 [P] [US3] Write `crates/mbr-blob-s3/tests/scrub.rs`: `scrub_url` drops query strings and keeps scheme/host/path; an `object_store::Error::Generic` carrying a presigned URL maps to a `BlobError` whose `Display`/`Debug` lack `X-Amz-Signature`

### Implementation for User Story 3

- [ ] T043 [US3] Implement `crates/mbr-blob-fs/src/path.rs` (key → path, canonical-root check, sidecar path) and `src/store.rs` (`FsBlobStore`, builder, atomic write temp+fsync+rename+dir fsync, modes, `write_once`, sidecar meta, weak etag, `list` by walking + sorting with continuation = last key, `copy`, `delete_prefix`, `HealthCheck`) until T039 passes
- [ ] T044 [P] [US3] Implement `crates/mbr-blob-fs/src/digest.rs` behind `digest` (`sha256_file`, `blake3_file`, `content_key`) with unit tests on known digests
- [ ] T045 [US3] Implement `crates/mbr-blob-s3/src/config.rs` (`S3Config::from_env/from_lookup`, `BucketPrefix`) until T040 passes
- [ ] T046 [US3] Implement `crates/mbr-blob-s3/src/store.rs` (`S3BlobStore::connect` building `AmazonS3` with path-style when endpoint set, `allow_http` only when configured, `Prefixed` for the bucket prefix, `BlobStore` impl, error mapping per `contracts/error-classification.md`, `HealthCheck`, spans) and `src/multipart.rs` (16 MiB threshold, `WriteMultipart` 8 MiB parts, 4 in flight, abort on error)
- [ ] T047 [US3] Implement `crates/mbr-blob-s3/src/presign.rs`: second `AmazonS3` built for `S3_PUBLIC_ENDPOINT`, `Signer::signed_url` for GET/PUT, `upload_ticket` wrapping `presign_put`, TTL ≤ 7 days check, `scrub_url` on every error path; passes T042
- [ ] T048 [US3] Implement `crates/mbr-blob-s3/src/admin.rs` behind `bucket-admin` (`ensure_bucket(create)` HeadBucket/CreateBucket, `apply_cors` PutBucketCors via `aws-sigv4` + `reqwest` + `quick-xml`); without the feature `ensure_bucket(false)` lists with limit 1 and `ensure_bucket(true)`/`apply_cors` return `Unsupported`
- [ ] T049 [US3] Run T041 against MinIO (`make test-integration`), fix until green
- [ ] T050 [US3] Write `README.md` + `llms.md` for `mbr-blob-core`, `mbr-blob-fs`, `mbr-blob-s3` (env table for `S3_*`, feature lists `mem`/`errors`, `digest`, `bucket-admin`, test adapter `MemoryBlobStore`); add `FsBlobStore` to `apps/example-service` behind a `--blob-dir` flag with a hard `HealthCheck`

**Checkpoint**: Blob core, fs and S3 complete; conformance identical across memory/fs/S3.

---

## Phase 6: User Story 4 - Envelope sealing with bound AAD and rotation (Priority: P2)

**Goal**: `mbr-seal` MS1 format, `KeyRing`, `rewrap`, key-file hardening, legacy readers.

**Independent Test**: `cargo test -p mbr-seal --all-features` passes offline: KAT vectors reproduce byte-exact blobs, every single-byte flip is rejected, cross-binding open fails, v1→v2 rewrap preserves `nonce||ct`, 10 MiB round-trip < 100 ms.

### Tests for User Story 4

- [ ] T051 [P] [US4] Write `crates/mbr-seal/tests/roundtrip.rs` (failing): seal/open with `FakeRandom`; each binding field changed → `Tampered`; `tenant: None` vs `Some("")` differ; every byte flip of a 16-byte-plaintext blob → `Malformed` for offsets 0..3 else `Tampered`; blobs shorter than 117 bytes → `Malformed`; `key_version()` reads the header; 10 MiB timing assertion (`< 100 ms`, `#[cfg(not(debug_assertions))]`)
- [ ] T052 [P] [US4] Write `crates/mbr-seal/tests/rotation.rs` (failing): ring {v1, v2 primary} opens v1 blob; `rewrap` yields `key_version == 2`, bytes 77.. identical, opens under a ring containing only v2; unknown version → `UnknownKeyVersion`; `rewrap` of a primary blob returns an equal blob
- [ ] T053 [P] [US4] Write `crates/mbr-seal/tests/keyfile.rs` (failing, `cfg(unix)`): modes 0400/0600 load; 0640/0644/0666 → `InsecureKeyFile { mode }`; `allow_permissive_mode` loads 0644 with a `warn!` (assert via `mbr_testkit_http::capture_logs` or `tracing-test`); 31-byte file, 65-hex-char file, empty file → `InvalidKeyMaterial` without echoing bytes; `from_lookup` with `MASTER_KEY`, `MASTER_KEY_FILE`, `MASTER_KEY_BASE64`; `KeyRing::from_lookup` with `MASTER_KEY_VERSION=3`, `MASTER_KEY_V1`, `MASTER_KEY_V2`
- [ ] T054 [P] [US4] Write `crates/mbr-seal/tests/kat.rs` loading `crates/mbr-seal/tests/vectors/ms1.json` (vectors enumerated in `contracts/seal-format.md`); the file is produced once by a `#[ignore]` generator test in the same file and committed; `open` must succeed and `seal` with `FakeRandom::from_seed(7)` must reproduce `blob_hex`
- [ ] T055 [P] [US4] Write `crates/mbr-seal/tests/legacy.rs` (features `legacy`, `unbound-aad`): fixtures produced by re-implementing the three legacy writers inside the test (finops `0x01||nonce||ct`, fathom `KS1`, viki `v1:b64:b64`) and asserting the readers open them; `SealerBuilder::unbound_aad()` logs one `warn!`; `Sealer::seal` output always starts with `MS1`

### Implementation for User Story 4

- [ ] T056 [US4] Implement `crates/mbr-seal/src/binding.rs` (`RecordBinding`, `canonical()` per contract; unit test byte layout) and `src/format.rs` (header constants, `Header::parse`, `Header::write`, `aad_wrap`, `aad_data`)
- [ ] T057 [P] [US4] Implement `crates/mbr-seal/src/key.rs` (`MasterKey` Zeroizing + redacted `Debug`, `from_bytes`, `from_file` with `std::os::unix::fs::PermissionsExt` mode check, hex/raw parsing, `from_env`/`from_lookup` via `mbr_config::env`, `KeyRing` + `from_env`/`from_lookup`) until T053 passes
- [ ] T058 [P] [US4] Implement `crates/mbr-seal/src/random.rs` (`RandomSource`, `OsRandom` via `chacha20poly1305::aead::OsRng`; `impl RandomSource for mbr_testkit::FakeRandom` behind feature `testkit`)
- [ ] T059 [US4] Implement `crates/mbr-seal/src/sealer.rs` (`Sealer`, `SealerBuilder`, `seal`, `open`, `rewrap`, `key_version`; one-shot AEAD with pre-sized buffer) until T051, T052, T054 pass
- [ ] T060 [US4] Implement `crates/mbr-seal/src/legacy.rs` (feature `legacy`) and `src/viki.rs` (feature `unbound-aad`, `warn!` once via `std::sync::Once`) until T055 passes
- [ ] T061 [US4] Write `crates/mbr-seal/README.md`, `llms.md` (features `legacy`, `unbound-aad`, `testkit`; env `MASTER_KEY*`), rotation and migration sections; add a `--master-key-file` arg and a sealed demo column to `apps/example-service`

**Checkpoint**: MVP scope (US1, US3 core+fs, US4, testkit) complete and demonstrated in `apps/example-service`.

---

## Phase 7: User Story 5 - Shared Redis cache (Priority: P3)

**Goal**: `RedisCache` over one `ConnectionManager` passing `cache_conformance!`, degraded health, `SET NX EX` locks, list queue.

**Independent Test**: `cargo test -p mbr-cache-redis --features integration,redis -- --ignored` passes against a Redis container; `CLIENT LIST` shows one connection for one `RedisCache` instance; stopping the container turns `HealthCheck` to `Degraded` and `get` to `Ok(None)` with `degrade_on_error`.

### Tests for User Story 5 (Redis)

- [ ] T062 [P] [US5] Write `crates/mbr-cache-redis/tests/redis_integration.rs` (features `integration`, `redis`; `#[ignore]`): `cache_conformance!(.., ignore)`; `one_connection_manager_per_process` (`CLIENT LIST` count before/after creating one cache and cloning it 5 times); `degraded_health_and_get_none_when_down` (pause container via `testcontainers` `pause`/`stop`); `rediss_required_for_non_loopback` (URL `redis://cache.internal:6379` → `Config` without connecting); `stale_lock_guard_cannot_delete_newer_lock`
- [ ] T063 [P] [US5] Write `crates/mbr-cache-redis/tests/classify.rs`: `RedisError` kinds → `CacheError` per `contracts/error-classification.md`, including `is_retryable()` and `ApiError` status

### Implementation for User Story 5 (Redis)

- [ ] T064 [US5] Implement `crates/mbr-cache-redis/src/redis/mod.rs` (`RedisConfig` from `REDIS_URL[_FILE|_BASE64]` via `mbr-config`, TLS rule, `RedisCacheBuilder`, `RedisCache` with one `ConnectionManager` + a dedicated blocking connection for `BRPOP`, `Cache` impl, `degrade_on_error`, spans), `src/redis/scripts.rs` (compare-and-delete `Script`), `src/redis/health.rs` (`PING` 1 s → `Up`/`Degraded`); classify fn passes T063
- [ ] T065 [US5] Run T062 against the container, fix until green
- [ ] T066 [US5] Write `crates/mbr-cache-redis/README.md` + `llms.md` (features `redis`, `mem`, `errors`; env `REDIS_URL`; "register as soft health check"; viki migration note: replace per-request `Client::open`)

---

## Phase 8: User Story 5 - Mongo store (Priority: P3, first-class)

**Goal**: `MongoStores::connect`, idempotent indexes with TTL, `HealthCheck`, `MongoArgs`, `MongoKv` passing `kv_conformance!`.

**Independent Test**: `cargo test -p mbr-store-mongo --features integration,clap -- --ignored` against a Mongo container: connect fails within 5 s when the port is closed, succeeds when up, `ensure_indexes` twice is a no-op, TTL index present, `kv_conformance!` passes, `HealthCheck` `Up`/`Down`.

### Tests for User Story 5 (Mongo)

- [ ] T067 [P] [US5] Write `crates/mbr-store-mongo/tests/config.rs`: URI without database → `Config("database missing from URI")`; `mongodb://db.internal/x` without `tls=true` → `Config` (TLS rule); `mongodb+srv://` passes the TLS rule; loopback passes; `MongoArgs` resolves `MONGODB_URI_FILE` via a `HashMap` lookup; `Debug` of `MongoConfig` redacts
- [ ] T068 [P] [US5] Write `crates/mbr-store-mongo/tests/classify.rs`: `ErrorKind::Write` 11000 → `Conflict` with index name, `ServerSelection` → `Unavailable` retryable, `Authentication` → `Config`, labels → `Unavailable`, `ApiError` statuses
- [ ] T069 [P] [US5] Write `crates/mbr-store-mongo/tests/mongo_integration.rs` (feature `integration`, `#[ignore]`): `connect_times_out_in_5s_on_closed_port` (bind a loopback listener, never accept), `connect_pings`, `ensure_indexes_idempotent_with_ttl` (inspect `list_indexes`, `expireAfterSeconds`), `kv_conformance!(.., ignore)` on `MongoKv<serde_json::Value>`, `health_down_after_stop`, `duplicate_key_is_conflict`

### Implementation for User Story 5 (Mongo)

- [ ] T070 [US5] Implement `crates/mbr-store-mongo/src/config.rs` (`MongoConfig`, TLS rule via `ClientOptions::parse` + `tls` inspection, database-name check, `MongoArgs` behind `clap` with `hide_env_values`, `into_config()`) until T067 passes
- [ ] T071 [P] [US5] Implement `crates/mbr-store-mongo/src/classify.rs` until T068 passes
- [ ] T072 [US5] Implement `crates/mbr-store-mongo/src/stores.rs` (`MongoStores::connect` with `server_selection_timeout`, initial `ping`, `database()`, `collection<T>()`, `HealthCheck` `ping` 2 s with span `db.ready_check` `db.system = "mongodb"`, redacted `Debug`) and `src/index.rs` (`IndexSpec`, `ensure_indexes` using `create_index` with names so re-runs are no-ops; `expire_after` → TTL option; `partial_filter`)
- [ ] T073 [US5] Implement `crates/mbr-store-mongo/src/kv.rs` (`MongoKv<V>` over `{_id, value, expires_at}`, TTL index spec, read-side expiry filter, `list_prefix` via `$regex: ^prefix` + `_id > cursor` ordering, span attributes) until T069 passes against the container
- [ ] T074 [US5] Write `crates/mbr-store-mongo/README.md` + `llms.md` (features `clap`, `mem`, `integration`; env `MONGODB_URI[_FILE]`; bopomofo/devbot adoption notes: ports + `MemoryKv` fakes)

**Checkpoint**: All adapters pass their suites; SC-002 satisfied under `make test-integration`.

---

## Phase 9: User Story 6 - Diesel and LISTEN/NOTIFY users not blocked (Priority: P3)

**Goal**: Prove the non-Postgres crates carry no `sqlx`/`tokio-postgres`; record LISTEN/NOTIFY as deferred.

**Independent Test**: `cargo tree -e normal -p mbr-seal -p mbr-blob-fs -p mbr-blob-core -p mbr-cache-redis -p mbr-store-mongo --all-features -i sqlx` reports no match; `--no-default-features` builds succeed.

- [ ] T075 [US6] Add `apps/xtask` subcommand or a `Makefile` target `deps-check` running `cargo tree -e normal --all-features -p <crate> -i sqlx` / `-i tokio-postgres` for `mbr-seal`, `mbr-blob-core`, `mbr-blob-fs`, `mbr-blob-s3`, `mbr-cache-redis`, `mbr-store-mongo` and failing when a match is found; add it to the `check` target and the `clippy` CI job
- [ ] T076 [P] [US6] Add a `cargo build -p <crate> --no-default-features` loop for all nine crates to the `deps-check` target (FR-019 default features empty except `mbr-store-postgres`)
- [ ] T077 [P] [US6] Record in `docs/guides/storage.md` "Deferred: Postgres LISTEN/NOTIFY (viki `notify.rs`, lyre `listener.rs`) — future spec; Diesel repos adopt seal/blob/cache only" and add the same line under `## When not to use` in `crates/mbr-store-postgres/llms.md`

---

## Phase 10: Polish & Cross-Cutting Concerns

- [ ] T078 [P] Write `docs/guides/storage.md`: choosing a store, env var table (`DATABASE_*`, `MONGODB_URI`, `S3_*`, `REDIS_URL`, `MASTER_KEY*`), TLS rule and `danger_plaintext`, health registration (hard vs soft), migration recipes from slam `libs/store`, finops `finops-store`, fathom `db.rs`, viki `security.rs` / Redis, offroad `showcase-object-store`
- [ ] T079 [P] Write/verify `llms.md` for every crate (`mbr-store-core`, `mbr-store-postgres`, `mbr-store-mongo`, `mbr-blob-core`, `mbr-blob-s3`, `mbr-blob-fs`, `mbr-seal`, `mbr-cache-redis`, `mbr-store-testkit`) with all six sections and every cargo feature named under `## Features`; doctest wiring example in each `src/lib.rs` compiles under `cargo test --doc`
- [ ] T080 Run `make llms` and commit regenerated `llms.txt` / `llms-full.txt`; `make llms-check` passes
- [ ] T081 [P] Audit redaction: grep test output of `make test-integration` for container passwords, presigned signatures and key hex; grep crate sources for `{url}`/`{uri}` interpolations in error strings; fix any hit
- [ ] T082 [P] Add `CHANGELOG.md` entry under Unreleased listing the nine crates and the MS1 format; note sqlx 0.9 / chacha20poly1305 pin for SC-006
- [ ] T083 Run full `make check` (fmt-check, lint with `-D warnings` across `--all-features`, test, deny, llms-check, deps-check) and `make test-integration`; confirm CI green
- [ ] T084 Validate `quickstart.md` by following it in `apps/example-service` from a clean clone; fix drift

---

## Dependencies & Execution Order

### Phase Dependencies

- Phase 1 → Phase 2 → user stories. Phase 2 is blocking: conformance suites (T012–T015) and core types (T005–T011) exist before any adapter.
- Phase 3 (US1) → Phase 4 (US2) (jobs/paging build on `PgStore`).
- Phase 5 (US3), Phase 6 (US4), Phase 7 (US5 Redis), Phase 8 (US5 Mongo) depend only on Phase 2 and run in parallel with Phase 3/4.
- Phase 9 (US6) after all crates exist. Phase 10 last.

### Within phases

- T006 before T007; T020–T023 before T024–T029; T039–T042 before T043–T048; T051–T055 before T056–T060; T062–T063 before T064; T067–T069 before T070–T073 (tests fail first).
- T016/T017/T018 (memory adapters) are the first consumers of the suites; disagreements are fixed in the fakes, not the suites, unless the contract itself is wrong (then update `contracts/*.md` in the same commit).
- T019 (containers) before any `[integration]` test runs (T030, T049, T065, T073).
- T031, T050, T061 (example-service wiring) after their crate is green.
- T079 → T080 (fragments before regeneration). T083 after everything.

### Parallel Opportunities

- Phase 2: T006, T008, T009, T010, T011 in parallel; then T012–T015 in parallel; then T016–T018 in parallel.
- After Phase 2, four independent tracks: Postgres (Phases 3–4), Blob (Phase 5), Seal (Phase 6), Redis + Mongo (Phases 7–8).
- Within each story, all `[P]` test tasks together, then `[P]` implementation tasks together.

## Parallel Example: Phase 2

```bash
Task: "Write failing cursor tests in crates/mbr-store-core/tests/cursor.rs"            # T006
Task: "Implement JobQueue + MemoryJobQueue in crates/mbr-store-core/src/jobs.rs"       # T008
Task: "Implement KvStore + MemoryKv in crates/mbr-store-core/src/kv.rs"               # T009
Task: "Implement blob core types in crates/mbr-blob-core/src/{key,types,store,error,prefix}.rs"  # T010
Task: "Implement Cache core in crates/mbr-cache-redis/src/{core,error}.rs"             # T011
```

## Implementation Strategy

### MVP First

1. Phases 1–2 (cores, memory adapters, conformance suites, container helpers).
2. Phase 3 (US1 `mbr-store-postgres` connect/migrate/health) → **validate** against the container and in `apps/example-service`.
3. Phase 5 tasks T039, T043, T044, T050 (`mbr-blob-core` + `mbr-blob-fs`) and Phase 6 (`mbr-seal`) → **validate** offline.
4. **MVP = `mbr-store-postgres` + `mbr-blob-core`/`mbr-blob-fs` + `mbr-seal` + `mbr-store-testkit`**, tag-able on its own.

### Incremental Delivery

5. Phase 4 (paging/locks/jobs) and Phase 8 (Mongo — first-class, lands alongside S3 not after it) and Phase 5 S3 tasks.
6. Phase 7 (Redis), Phase 9 (US6 checks), Phase 10 (guide, llms, CHANGELOG, full gate).

### Verification while iterating

Each task gates on its crate's `cargo test -p <crate> --all-features` (containers excluded) and `cargo clippy -p <crate> --all-targets --all-features -- -D warnings`; `make test-integration` once per phase that touches an adapter; `make check` once at the end of the batch (Phase 10).

## Notes

- Commit after each task or checkpoint (signed, via the gitops server).
- `#[ignore]` + `cfg(feature = "integration")` is mandatory for anything that needs Docker (SC-003).
- No `unwrap`/`expect` outside `tests/` and `#[cfg(test)]`; `clippy.toml` already allows them in tests.
- Never log, `Debug`-print or include in errors: connection URLs, presigned query strings, key material.
