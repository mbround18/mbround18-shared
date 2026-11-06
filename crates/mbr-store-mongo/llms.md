## Purpose
MongoDB adapter: TLS-enforced MongoConfig, typed collections, index reconciliation, KvStore and error classification. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `clap`: `MongoArgs`, a flattenable `clap::Args` group over `MONGO_URL` / `MONGO_DB`.
- `mem`: Re-export of the in-memory stores from `mbr-store-core` for tests.
- `integration`: Testcontainers-backed MongoDB tests (run with `make test-integration`).

## Environment
None yet.

## Wiring example
```rust
// use mbr_store_mongo::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
