## Purpose
Filesystem BlobStore: atomic temp+fsync+rename writes, restrictive modes, metadata sidecars and write-once mode. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `digest`: BLAKE3 content digests as strong etags instead of size+mtime.

## Environment
None yet.

## Wiring example
```rust
// use mbr_blob_fs::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
