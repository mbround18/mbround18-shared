## Purpose
S3-compatible BlobStore over object_store: multipart uploads, presigned GET/PUT, bucket bootstrap and CORS. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `bucket-admin`: `ensure_bucket` and `apply_cors` through SigV4-signed REST calls.
- `integration`: Testcontainers-backed MinIO tests (run with `make test-integration`).

## Environment
None yet.

## Wiring example
```rust
// use mbr_blob_s3::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
