## Purpose
Object-storage port: BlobKey, Body, BlobStore and Presign traits, BlobError, Prefixed and an in-memory store. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `mem`: `MemoryBlobStore` with `memory://` presigned URLs for tests.
- `errors`: `From<BlobError> for mbr_errors::ApiError`.

## Environment
None yet.

## Wiring example
```rust
// use mbr_blob_core::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
