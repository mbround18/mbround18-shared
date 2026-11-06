## Purpose
Storage-agnostic core: StoreError, keyset Cursor/Page/Limit, KvStore and JobQueue traits. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `mem`: In-memory `MemoryKv` and `MemoryJobQueue` for tests and local development.

## Environment
None yet.

## Wiring example
```rust
// use mbr_store_core::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
