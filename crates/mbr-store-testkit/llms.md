## Purpose
One conformance suite per storage port, so every adapter is tested against the same contract: `blob_store_conformance!`, `presign_conformance!`, `cache_conformance!`, `kv_conformance!` and `job_queue_conformance!` each expand to a module with one `#[tokio::test]` per contract row (append `, ignore` for container-backed callers). The same rows are available as `pub async fn *_suite(factory)` under `conformance::{blob, presign, cache, kv, jobs}`. Deterministic helpers: `bytes(n, seed)`, `stream_of(bytes, chunk)` and re-exported `FakeClock`, `FakeRandom`, `Clock`, `SystemClock`.

## When not to use
- Do not add this crate to `[dependencies]`; it is a dev-dependency (`mbr-store-testkit = { ..., features = ["integration"] }` under `[dev-dependencies]`).
- Do not skip failing rows by filtering the suite; fix the adapter, or if the contract is wrong, change `specs/007-storage/contracts/*.md` and the suite in the same commit.
- Do not call the container helpers outside a tokio runtime or hold them in a `static`; they are `Arc`s whose last drop removes the container.

## Features
- `integration`: Shared testcontainers helpers under `containers`: `postgres()` (postgres:16-alpine, database `mbr_test`, NOLOGIN role `app` with grants), `mongo()` (mongo:7, database `mbr_test`), `redis()` (redis:7-alpine) and `minio()` (an S3-compatible RustFS server with static credentials and the reserved bucket `mbr-test`). URLs are `SecretString`, hosts are loopback, `Debug` never prints credentials.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `DOCKER_HOST` | unix socket | Where `testcontainers` finds the daemon (feature `integration` only) |

## Wiring example
```rust
// tests/mem_conformance.rs of an adapter crate
#![allow(clippy::unwrap_used, clippy::expect_used)]
use mbr_store_testkit::FakeClock;

mbr_store_testkit::blob_store_conformance!(|| async { my_crate::MyBlobStore::new_for_test() });
mbr_store_testkit::presign_conformance!(|| async { my_crate::MyBlobStore::new_for_test() });
mbr_store_testkit::cache_conformance!(|| async {
    let clock = FakeClock::epoch();
    (my_crate::MyCache::new("svc", clock.clone()).unwrap(), clock)
});

// tests/redis_integration.rs, compiled only with --features integration, run by `make test-integration`
#[cfg(feature = "integration")]
mbr_store_testkit::cache_conformance!(
    || async {
        let redis = mbr_store_testkit::containers::redis().await.expect("docker");
        (my_crate::RedisCache::connect_url(&redis.url).await.unwrap(), FakeClock::epoch())
    },
    ignore
);
```

## Test adapter
This crate is the test adapter. Its own tests run the suites against the memory adapters in `mbr-store-core`, `mbr-blob-core` and `mbr-cache-redis`, and `tests/containers.rs` (`#[ignore]`) proves every helper starts on loopback, is shared while held and redacts credentials.
