# Implementation Plan: Storage, Blobs, Sealing and Cache

**Branch**: `007-storage` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/007-storage/spec.md`

## Summary

Collapse the sibling repos' Postgres pool/migrate/health/error code, two S3 clients, four atomic file writers, three XChaCha20-Poly1305 implementations and the per-request Redis client into one crate family: `mbr-store-core` (driver-free `StoreError`, keyset `Cursor`/`Page`, `JobQueue` and `KvStore` ports with memory fakes), `mbr-store-postgres` (sqlx 0.9 pool with owner/app role split, embedded migrator macros, classification, advisory lock, `SKIP LOCKED` job queue, optional SQLite), `mbr-store-mongo` (connect, idempotent indexes, health, `KvStore` adapter), `mbr-blob-core` + `mbr-blob-s3` (object_store 0.14) + `mbr-blob-fs` (atomic writes), `mbr-seal` (MS1 envelope format, key ring, rewrap), `mbr-cache-redis` (one `ConnectionManager`, cache-aside, `SET NX EX` locks, list queue, degraded health) and `mbr-store-testkit` (one conformance suite per port, testcontainers behind `integration`). Every adapter implements `HealthCheck` (003), consumes `DatabaseConfig` (002) and maps its errors into `ApiError` (003). TLS to Postgres, Mongo and Redis is required unless the peer is loopback or the caller opts in with `danger_plaintext`.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (workspace pin from 001); `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests (workspace clippy lints).

**Primary Dependencies**:

| Crate | Version | Features | Used by |
|---|---|---|---|
| `sqlx` | 0.9 | `runtime-tokio`, `tls-rustls`, `postgres`, `migrate`, `uuid`, `chrono`; `sqlite` added by the `sqlite` feature | mbr-store-postgres |
| `chrono` | 0.4 | `serde` | time type everywhere (see research R2: `object_store::ObjectMeta::last_modified` and `bson`'s `chrono-0_4` feature already use chrono; one time crate in the tree) |
| `mongodb` | 3 | default (tokio runtime, rustls); `bson` with `chrono-0_4`, `uuid-1`, `serde_with-3` | mbr-store-mongo |
| `object_store` | 0.14 | `aws` | mbr-blob-s3 |
| `aws-sigv4` + `reqwest` (rustls) | current | — | mbr-blob-s3 feature `bucket-admin` only (research R6) |
| `redis` | ≥ 0.32 (pin to the current 1.x line at implementation; viki is already on 1.4) | `tokio-rustls-comp`, `connection-manager`, `script` | mbr-cache-redis feature `redis` |
| `chacha20poly1305` | 0.10 per the planning brief (spec says 0.11; use the current stable release, the MS1 wire format does not depend on it) | default (`alloc`, `getrandom`) | mbr-seal |
| `zeroize` | 1 | `derive` | mbr-seal (keys, plaintext), mbr-store-* (`Debug` redaction helpers come from `secrecy`) |
| `secrecy` | 0.10 | `serde` | all config structs |
| `base64` | 0.22 | — | cursor encoding, legacy viki format |
| `bytes`, `futures` | current | — | blob `Body` streams |
| `sha2` 0.10 / `blake3` 1 | current | — | mbr-blob-fs feature `digest` |
| `testcontainers` + `testcontainers-modules` (`postgres`, `mongo`, `redis`, `minio`) | 0.25 / matching line | — | mbr-store-testkit feature `integration` (dev-only, `#[ignore]`) |
| workspace crates | — | — | `mbr-config` (env resolution, `DatabaseConfig`), `mbr-errors` (`ApiError`), `mbr-health` (`HealthCheck`), `mbr-testkit` (`Clock`, `FakeRandom`, `FakeClock`) |

**Storage**: PostgreSQL 16+ (adapter), SQLite (opt-in feature, WAL), MongoDB 7+ (adapter), S3-compatible object storage (AWS, MinIO, R2), local filesystem, Redis 7+.

**Testing**: `cargo test --workspace --all-features` offline: conformance suites against memory adapters, `mbr-blob-fs` on `tempfile`, `mbr-seal` known-answer vectors, SQLite store for migrate/classify/paging without a server. Container-backed suites compile only with `--features integration`, are `#[ignore]`, and run via `make test-integration` (`-- --ignored`). `#[sqlx::test]` is re-exported for adopters that provide `DATABASE_URL` in CI; this repo does not rely on it (research R12).

**Target Platform**: Linux x86_64 servers and containers (distroless, uid 65532). `mbr-blob-fs` permission handling is Unix-only (`cfg(unix)`); other crates are platform-neutral.

**Project Type**: Library crates under `crates/*`; `apps/example-service` grows a `PgStore` + `/readyz` wiring as the worked example.

**Performance Goals**: `mbr-seal` round-trips 10 MiB in < 100 ms (SC-004); S3 multipart with 8 MiB parts, 4 parts in flight; Postgres readiness probe bounded to 2 s; Redis `get_or_compute` runs the compute closure once per process under contention.

**Constraints**: No `openssl` in the tree (001 `deny.toml`); secrets are `SecretString`/`Zeroizing` end to end and never appear in `Debug`, errors or spans; presigned URLs are stripped of query strings before entering any error; default features empty except `mbr-store-postgres = ["postgres"]` (FR-019); core crates carry no vendor SDK (Constitution I).

**Scale/Scope**: 9 crates (8 from the spec plus `mbr-store-core`, see Complexity Tracking), ~55 source files, 4 conformance suites, 4 container helpers, 1 Makefile target, 1 guide.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS with one addition | `mbr-blob-core` (BlobStore/Presign + `MemoryBlobStore` under `mem`), `mbr-store-core` (StoreError, Cursor/Page, JobQueue/KvStore ports + `MemoryJobQueue`/`MemoryKv` under `mem`) and `mbr-cache-redis::core` (Cache trait, `MemoryCache` under `mem`) hold no driver. Adapters: `mbr-store-postgres`, `mbr-store-mongo`, `mbr-blob-s3`, `mbr-blob-fs`, `mbr-cache-redis` (feature `redis`). `sqlx` types appear in the Postgres adapter's public API under the database exception. `mbr-store-core` is the one crate not named in the spec; justified below. |
| II. Adoptable in one line, explained in one file | PASS | Every crate ships `llms.md`, a doctest wiring example in `lib.rs`, builder-first APIs (`PgStore::builder(cfg).connect()`, `S3Config::from_env()`, `KeyRing::from_env()`, `RedisCache::builder("svc")`). `make llms` regenerates the index. |
| III. Modern Rust, strictly linted | PASS | Edition 2024, MSRV 1.99.1, `forbid(unsafe_code)`, `#[non_exhaustive]` thiserror enums with `Result<T>` aliases, RPITIT traits with `Send` futures and `Dyn*` wrappers only at the `Arc<dyn>` boundary, feature-gated adapters, runtime toggles (`danger_plaintext`, `write_once`, `degrade_on_error`) are config not cargo features. `unbound-aad` and `legacy` are cargo features because they gate the *existence* of a dangerous API, not its runtime behaviour. |
| IV. Test-first and deterministic | PASS | Conformance suites in `mbr-store-testkit` are written before adapters and invoked by every adapter. `MemoryCache` takes a `Clock`; `Sealer` takes a `RandomSource`; known-answer vectors are checked in. Containers only behind `integration` + `#[ignore]`. |
| V. Observability and operability | PASS | Spans `db.ready_check`, `db.query`, `db.migrate`, `blob.put` etc. with `db.system` / `rpc.system` attributes; every adapter implements `HealthCheck`; Redis reports `Degraded`; secrets from env or `*_FILE` through `mbr-config`. |
| Workspace layout | PASS | All code under `crates/mbr-*`; `apps/example-service` gains wiring only; guide in `docs/guides/storage.md`. |

Post-design re-check: one justified deviation (the extra crate), recorded in Complexity Tracking. No other violations.

## Phase 0: Research

See [research.md](research.md). Headline decisions: `chrono` as the single time crate (R2); presigned PUT/GET through `object_store::signer::Signer` with a second signing-only client bound to `S3_PUBLIC_ENDPOINT`, no POST-policy tickets and therefore no `rusty-s3` unless the user asks (R5, flagged); bucket creation and CORS behind feature `bucket-admin` using `aws-sigv4` + `reqwest` because `object_store` has no bucket-level API (R6, flagged); `after_connect` runs `SELECT set_config('role', $1, false)` so the role name is a bind parameter (R3); `StoreError` classification by `sqlx::error::ErrorKind` first and SQLSTATE second (R7); versioned base64url cursor (R8); MS1 header and AAD rules (R9); `<service>:<area>:<id>` cache keys (R10); TLS enforcement with loopback exemption and `danger_plaintext` (R4).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `PgStore`, `SqliteStore`, `MongoStores`, `BlobStore`/`Presign`, `Sealer`/`KeyRing`, `Cache`, `StoreError` with codes and `is_retryable()`, `Cursor`/`Page`/`Keyset`, migration helper API.

### Contracts

- [contracts/pg-store.md](contracts/pg-store.md): connect sequence, `after_connect` statements, migration semantics, health, macros.
- [contracts/blob-store.md](contracts/blob-store.md): `BlobStore`/`Presign` operation semantics every adapter must honour; key rules.
- [contracts/seal-format.md](contracts/seal-format.md): MS1 byte layout, AAD canonicalisation, key file rules, legacy readers.
- [contracts/cache.md](contracts/cache.md): key namespace, lock and queue semantics, degraded behaviour.
- [contracts/error-classification.md](contracts/error-classification.md): sqlx / SQLite / Mongo / Redis / object_store errors → `StoreError`/`BlobError`/`CacheError` → `ApiError`.
- [contracts/testkit.md](contracts/testkit.md): conformance macros per trait, container helpers, gating rules.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/007-storage/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── pg-store.md
│   ├── blob-store.md
│   ├── seal-format.md
│   ├── cache.md
│   ├── error-classification.md
│   └── testkit.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/
├── mbr-store-core/                  # driver-free store types (features: mem)
│   ├── Cargo.toml                   # deps: thiserror, serde, serde_json, base64, tracing, mbr-errors; [mem] mbr-testkit
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs                   # doc header + wiring doctest; re-exports
│   ├── src/error.rs                 # StoreError, Result, codes, is_retryable(), From<StoreError> for ApiError
│   ├── src/cursor.rs                # Cursor, Page<T>, Keyset trait, Limit
│   ├── src/jobs.rs                  # Job, JobId, JobQueue trait, Backoff; MemoryJobQueue [mem]
│   ├── src/kv.rs                    # KvStore trait, KvEntry; MemoryKv [mem]
│   └── tests/cursor.rs              # encode/decode/tamper/limit clamp
├── mbr-store-postgres/              # features: default=["postgres"], postgres, sqlite, testkit, integration
│   ├── Cargo.toml
│   ├── llms.md
│   ├── README.md
│   ├── migrations/0001_mbr_jobs.sql # DDL adopters embed for PgJobQueue (include_str! via jobs::JOBS_MIGRATION)
│   ├── src/lib.rs                   # re-exports sqlx, sqlx::test, StoreError, cursor; doctest
│   ├── src/options.rs               # PgStoreOptions / PgStoreBuilder (danger_plaintext, ready_timeout, max_limit)
│   ├── src/tls.rs                   # sslmode enforcement + loopback detection (shared by sqlite? no: pg only)
│   ├── src/pg.rs                    # PgStore: connect, after_connect, migrate, migrate_to [testkit], HealthCheck, Debug redaction
│   ├── src/classify.rs              # classify(sqlx::Error) -> StoreError (pg + sqlite)
│   ├── src/macros.rs                # migrations_build_script!, migrate!
│   ├── src/lock.rs                  # advisory_xact_lock
│   ├── src/jobs.rs                  # PgJobQueue (FOR UPDATE SKIP LOCKED)
│   ├── src/paging.rs                # fetch_page helper over Keyset + sqlx QueryBuilder
│   ├── src/sqlite.rs                # SqliteStore [sqlite]
│   ├── src/schema_harness.rs        # SchemaHarness [testkit]
│   ├── tests/classify.rs            # pure tests on synthesised sqlx errors
│   ├── tests/sqlite_store.rs        # [sqlite] migrate, drift, classify, paging offline
│   ├── tests/pg_integration.rs      # [integration] #[ignore]: connect/role/migrate/health/lock/jobs conformance
│   └── tests/migrations/            # fixture migrations for the sqlite/pg tests
├── mbr-store-mongo/                 # features: clap, mem (re-export MemoryKv), integration
│   ├── Cargo.toml                   # deps: mongodb 3, bson, secrecy, mbr-config, mbr-health, mbr-store-core
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/config.rs                # MongoConfig { uri: SecretString, server_selection_timeout, danger_plaintext }, MongoArgs [clap]
│   ├── src/stores.rs                # MongoStores::connect, database(), collection<T>(), HealthCheck (ping)
│   ├── src/index.rs                 # IndexSpec, ensure_indexes (idempotent, TTL)
│   ├── src/classify.rs              # mongodb::error::Error -> StoreError
│   ├── src/kv.rs                    # MongoKv: KvStore over one collection (+ TTL index)
│   └── tests/mongo_integration.rs   # [integration] #[ignore]: connect timeout, indexes, kv conformance, health
├── mbr-blob-core/                   # features: mem, errors
│   ├── Cargo.toml                   # deps: thiserror, bytes, futures, chrono, serde, tracing; [errors] mbr-errors; [mem] tokio sync
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/key.rs                   # BlobKey newtype + validation
│   ├── src/types.rs                 # Body, Blob, BlobMeta, PutOptions, ListPage, Range
│   ├── src/store.rs                 # BlobStore, Presign, UploadTicket, DynBlobStore
│   ├── src/error.rs                 # BlobError, Result; From<BlobError> for ApiError [errors]
│   ├── src/prefix.rs                # Prefixed<S>: key-prefix wrapper for any BlobStore
│   ├── src/mem.rs                   # MemoryBlobStore [mem]
│   └── tests/mem_conformance.rs     # blob_store_conformance!(MemoryBlobStore)
├── mbr-blob-s3/                     # features: bucket-admin
│   ├── Cargo.toml                   # deps: object_store(aws), mbr-blob-core, mbr-config, mbr-health, secrecy, url, http; [bucket-admin] aws-sigv4, reqwest, quick-xml
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/config.rs                # S3Config::from_env / from_lookup, BucketPrefix (63-char rule)
│   ├── src/store.rs                 # S3BlobStore: BlobStore impl, HealthCheck, error mapping, URL scrubbing
│   ├── src/multipart.rs             # 8 MiB parts over 16 MiB threshold via WriteMultipart
│   ├── src/presign.rs               # Presign impl via object_store::signer::Signer on a public-endpoint client
│   ├── src/admin.rs                 # ensure_bucket(create), apply_cors [bucket-admin]
│   └── tests/minio_integration.rs   # [integration] #[ignore]: conformance, multipart, presign, ensure_bucket
├── mbr-blob-fs/                     # features: digest
│   ├── Cargo.toml                   # deps: mbr-blob-core, tokio(fs), tempfile(dev), chrono; [digest] sha2, blake3, hex
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/path.rs                  # key -> path mapping, escape prevention, sidecar meta path
│   ├── src/store.rs                 # FsBlobStore: atomic temp+fsync+rename, modes 0700/0600, write_once, HealthCheck
│   ├── src/digest.rs                # sha256/blake3 helpers, content-addressed key [digest]
│   └── tests/fs_conformance.rs      # blob_store_conformance!(FsBlobStore in tempdir) + write_once + escape cases
├── mbr-seal/                        # features: legacy, unbound-aad, testkit
│   ├── Cargo.toml                   # deps: chacha20poly1305, zeroize, thiserror, secrecy, tracing, mbr-config(env), base64 [unbound-aad]
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/binding.rs               # RecordBinding, canonical AAD encoding
│   ├── src/key.rs                   # MasterKey (Zeroizing), from_file (mode check), from_env, KeyRing
│   ├── src/format.rs                # MS1 header read/write
│   ├── src/random.rs                # RandomSource trait, OsRandom; impl for mbr_testkit::FakeRandom [testkit]
│   ├── src/sealer.rs                # Sealer, SealerBuilder, seal/open/rewrap
│   ├── src/legacy.rs                # finops v1 and fathom KS1 readers [legacy]
│   ├── src/viki.rs                  # Legacy::viki_v1 reader [unbound-aad]
│   ├── tests/kat.rs                 # known-answer vectors from tests/vectors/ms1.json
│   ├── tests/roundtrip.rs           # seal/open, cross-binding rejection, tamper every byte
│   ├── tests/rotation.rs            # v1 -> v2 rewrap
│   ├── tests/keyfile.rs             # mode and length checks
│   └── tests/vectors/ms1.json
├── mbr-cache-redis/                 # features: redis, mem, errors
│   ├── Cargo.toml                   # deps: thiserror, serde, serde_json, tracing, mbr-health; [redis] redis, mbr-config, secrecy; [mem] mbr-testkit, tokio
│   ├── llms.md
│   ├── README.md
│   ├── src/lib.rs
│   ├── src/core.rs                  # Cache trait, LockGuard, KeyNamespace, QueueName
│   ├── src/error.rs                 # CacheError; From<CacheError> for ApiError [errors]
│   ├── src/mem.rs                   # MemoryCache<C: Clock> [mem]
│   ├── src/redis/mod.rs             # RedisCache, RedisCacheBuilder, RedisConfig (REDIS_URL[_FILE], danger_plaintext) [redis]
│   ├── src/redis/scripts.rs         # compare-and-delete unlock script [redis]
│   ├── src/redis/health.rs          # PING -> Up | Degraded [redis]
│   ├── tests/mem_conformance.rs     # cache_conformance!(MemoryCache, FakeClock)
│   └── tests/redis_integration.rs   # [integration] #[ignore]: conformance, one-connection check, degraded health
└── mbr-store-testkit/               # features: integration ; publish = true (dev-dependency crate)
    ├── Cargo.toml                   # deps: mbr-store-core(mem), mbr-blob-core(mem), mbr-cache-redis(mem), mbr-testkit, tokio, bytes, futures; [integration] testcontainers, testcontainers-modules
    ├── llms.md
    ├── README.md
    ├── src/lib.rs
    ├── src/blob.rs                  # blob_store_conformance! + async fn blob_store_suite
    ├── src/cache.rs                 # cache_conformance! + cache_suite
    ├── src/kv.rs                    # kv_conformance! + kv_suite
    ├── src/jobs.rs                  # job_queue_conformance! + job_queue_suite
    └── src/containers.rs            # postgres(), mongo(), redis(), minio() [integration]

apps/example-service/
├── Cargo.toml                       # + mbr-store-postgres, mbr-blob-fs, mbr-seal
├── llms.md                          # updated wiring
├── migrations/0001_init.sql
├── build.rs                         # mbr_store_postgres::migrations_build_script!()
└── src/main.rs                      # PgStore::builder(cfg).connect(); migrate(); /readyz hard check

Makefile                             # + test-integration target
docs/guides/storage.md               # adopter guide: choosing a store, env vars, migration from slam/finops/fathom/viki
llms.txt, llms-full.txt              # regenerated by `make llms`
```

**Structure Decision**: One library crate per adapter under `crates/`, three driver-free cores (`mbr-store-core`, `mbr-blob-core`, `mbr-cache-redis::core`), and a single `mbr-store-testkit` so every adapter runs the identical suite. In-memory adapters live in the core crates behind `mem` so tests never need a container. The Postgres crate re-exports `mbr-store-core` items (`mbr_store_postgres::StoreError`) so the import paths in the spec remain valid.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| 9th crate `mbr-store-core` (not in the spec's crate list) | `StoreError`, `From<StoreError> for ApiError`, `Cursor`/`Page`, `JobQueue` and `KvStore` ports are needed by both `mbr-store-postgres` and `mbr-store-mongo`; Constitution I forbids a core type living in a crate that depends on a driver, and US6 forbids Mongo adopters pulling `sqlx`. | Putting the types in `mbr-store-postgres` with `sqlx` optional (`default-features = false`) keeps the tree clean but makes Mongo adopters depend on a crate named `postgres`; duplicating `StoreError` per adapter breaks the single `ApiError` mapping. Flagged to the user; fallback is the `default-features = false` arrangement. |
| `Cache` core trait lives inside `mbr-cache-redis` rather than a `mbr-cache-core` crate | Spec FR-016 places it there; only one vendor adapter exists today and the trait compiles with no features enabled. | A separate core crate is the pattern elsewhere, but a 10th crate for a single adapter fails "a new crate needs a documented reason". Revisit when a second cache adapter appears. |
| `aws-sigv4` + `reqwest` behind `bucket-admin` | `object_store` 0.14 has no CreateBucket/PutBucketCors; spec FR-012 requires `ensure_bucket` and `apply_cors`. | Hand-rolled SigV4 is ~150 lines of security-sensitive code; `aws-sdk-s3` is far heavier; dropping the requirement contradicts the spec. Default build excludes both deps. |
