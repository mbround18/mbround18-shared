## Purpose
Cache port with Redis adapter: namespaced keys, TTL get/set, get_or_compute with a lock, exclusive locks and FIFO queues. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `redis`: `RedisCache` over `redis::aio::ConnectionManager` (TLS required outside loopback).
- `mem`: `MemoryCache` driven by a `Clock` for tests.
- `errors`: `From<CacheError> for mbr_errors::ApiError`.
- `integration`: Testcontainers-backed Redis tests (run with `make test-integration`).

## Environment
None yet.

## Wiring example
```rust
// use mbr_cache_redis::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
