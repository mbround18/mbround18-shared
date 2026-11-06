# Contract: mbr-store-testkit

A dev-dependency crate (`publish = true`, README note "tests only"). Default features: none. Feature `integration` adds the container helpers.

## Conformance macros

Each macro takes a factory expression returning a fresh, empty adapter per test and expands to a module with one `#[tokio::test]` per case. An optional `ignore` flag marks every generated test `#[ignore]` (used by container-backed callers). The same cases are exposed as `pub async fn *_suite(factory)` for callers that want one test per container.

```rust
// adapter crate: tests/conformance.rs
mbr_store_testkit::blob_store_conformance!(|| async { MemoryBlobStore::new() });
mbr_store_testkit::blob_store_conformance!(|| async { minio_store().await }, ignore);
mbr_store_testkit::cache_conformance!(|| async { let clock = FakeClock::default(); (MemoryCache::new("svc", clock.clone()), clock) });
mbr_store_testkit::kv_conformance!(|| async { MemoryKv::<serde_json::Value, _>::new(FakeClock::default()) });
mbr_store_testkit::job_queue_conformance!(|| async { MemoryJobQueue::<serde_json::Value, _>::new(FakeClock::default()) });
```

### `blob_store_conformance!` cases

`put_get_roundtrip`, `put_overwrites`, `put_if_none_match_rejects_existing`, `get_missing_is_none`, `head_matches_put_meta`, `get_range_clamps`, `delete_is_idempotent`, `list_prefix_ordered_and_paged` (250 keys, limit 100), `list_empty_prefix`, `copy_overwrites_and_missing_is_not_found`, `delete_prefix_counts`, `stream_body_unknown_size` (20 MiB stream, exercises multipart on S3), `etag_changes_on_content_change`, `invalid_keys_rejected_before_io`, `health_is_up`. When the adapter also implements `Presign` the caller adds `presign_conformance!` (`presign_get_url_has_expiry`, `presign_put_then_head`, `error_does_not_leak_signature`).

### `cache_conformance!` cases

`set_get_roundtrip`, `miss_is_none`, `ttl_expires_with_clock` (memory: `clock.advance`; redis: `ttl = 1 s` + real sleep is the one allowed wait, capped at 1.5 s), `delete_reports_existence`, `get_or_compute_runs_once_under_contention` (10 tasks), `get_or_compute_propagates_error_and_releases_lock`, `try_lock_is_exclusive`, `lock_release_is_compare_and_delete` (a stale guard cannot delete a newer lock), `queue_fifo_and_timeout`, `poisoned_value_is_serde_error_and_deleted`, `invalid_keys_rejected`.

### `kv_conformance!` cases

`put_get_roundtrip`, `missing_is_none`, `ttl_expiry` (clock-driven in memory; Mongo TTL monitor runs every 60 s so the Mongo caller filters expired entries on read and the suite accepts either), `delete_reports_existence`, `list_prefix_paged_stable` (250 keys, pages of 100, insert during paging does not duplicate or skip), `invalid_cursor_rejected`.

### `job_queue_conformance!` cases

`enqueue_claim_complete`, `claim_respects_available_at`, `lease_expiry_makes_job_claimable_again`, `fail_applies_backoff_and_increments_attempts`, `claim_filters_by_kind`, `concurrent_claimers_never_share_a_job` (4 claimers, 10 jobs; memory uses a `Barrier`, Postgres uses real concurrency), `complete_unknown_is_not_found`.

## Container helpers (feature `integration`)

```rust
pub async fn postgres() -> Result<Arc<Postgres>, ContainerError>;   // testcontainers-modules postgres:16-alpine; creates role `app` (NOLOGIN) granted on schema public; returns url (as `app`-capable login), owner_url, app_role = "app"
pub async fn mongo() -> Result<Arc<Mongo>, ContainerError>;         // mongo:7; uri includes database `mbr_test`
pub async fn redis() -> Result<Arc<Redis>, ContainerError>;         // redis:7-alpine; url redis://127.0.0.1:<port>
pub async fn minio() -> Result<Arc<Minio>, ContainerError>;         // rustfs/rustfs (MinIO's public images are no longer published) with root user/password; bucket `mbr-test` created lazily by `ensure_bucket(true)`
```

- Helpers return `SecretString` URLs and never print them.
- All container URLs are loopback, so adapters' TLS enforcement passes without `danger_plaintext`.
- Every test that calls a helper is `#[ignore]` and lives in a file compiled only with `#[cfg(feature = "integration")]` so the default `cargo test --workspace --all-features` neither needs Docker nor compiles `testcontainers`. (`--all-features` does compile them; the `#[ignore]` keeps them from running — SC-003.)
- `make test-integration` = `cargo test --workspace --all-features -- --ignored --test-threads=4`.
- Containers are shared within one test binary through `Mutex<Weak<T>>`: every caller gets the same `Arc` while one is alive, and the container is removed when the last `Arc` drops (testcontainers 0.27 has no reaper). Tests hold the `Arc` for their whole body.

## Deterministic helpers

Re-exports `mbr_testkit::{FakeClock, FakeRandom, SystemClock}` and provides `fn bytes(n: usize, seed: u64) -> Bytes` (seeded, for large bodies) and `fn stream_of(bytes, chunk) -> Body`.

## Dependency rules

Depends on `mbr-store-core` (`mem`), `mbr-blob-core` (`mem`), `mbr-cache-redis` (`mem`, not `redis`), `mbr-testkit`, `tokio`, `bytes`, `futures`, `serde_json`. Never on an adapter crate or a driver: a new adapter depends on the testkit, not the other way round.
