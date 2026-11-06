## Purpose
Conformance suites and container helpers for BlobStore, Presign, Cache, KvStore and JobQueue implementations. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `integration`: Shared testcontainers helpers: `postgres()`, `mongo()`, `redis()`, `minio()`.

## Environment
None yet.

## Wiring example
```rust
// use mbr_store_testkit::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
