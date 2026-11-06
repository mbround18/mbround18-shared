## Purpose
Object-storage port shared by `mbr-blob-s3` and `mbr-blob-fs`: `BlobKey` (validated, no leading `/`, `//`, `..`, control bytes, 1024 bytes max), `Body` (bytes or a stream with an optional size hint), the `BlobStore` trait (`put` with `PutOptions { content_type, cache_control, if_none_match }`, `get`, `get_range`, `head`, `delete`, `list(prefix, continuation)`, `copy`, `delete_prefix`), the `Presign` trait (`presign_get`, `presign_put`, `upload_ticket` with `UploadConstraints`), `BlobError` with `is_retryable()` and `scrub_url` (signatures never reach logs), `Prefixed<S>` for per-tenant key scoping and `DynBlobStore` for object-safe use.

## When not to use
- Do not implement `BlobStore` over the AWS SDK or `object_store` here; this crate has no HTTP client. Adapters live in `mbr-blob-s3`/`mbr-blob-fs`.
- Do not use `MemoryBlobStore` outside tests; `memory://` presigned URLs are not fetchable.
- Do not build keys by string concatenation across tenants; wrap the store in `Prefixed::new(store, "tenants/<id>")` so listing and `delete_prefix` cannot escape.
- Do not log a presigned URL or a `BlobError` with `{:?}` before `scrub_url`; the `Display` form is already scrubbed.

## Features
- `mem`: `MemoryBlobStore` (SHA-256 ETags, `max_size` to exercise `TooLarge`, `memory://` presigned URLs with a fake signature so scrubbing is tested).
- `errors`: `From<BlobError> for mbr_errors::ApiError` (`NotFound` 404, `AlreadyExists` 409, `TooLarge` 413, `InvalidKey` 400, `Unavailable` 503, else 500).

## Environment
None; adapters read `S3_*` or `BLOB_DIR` themselves.

## Wiring example
```rust
use std::time::Duration;
use bytes::Bytes;
use mbr_blob_core::{BlobKey, BlobStore, Body, MemoryBlobStore, Prefixed, Presign, PutOptions, UploadConstraints};

async fn demo() -> mbr_blob_core::Result<()> {
    let inner = MemoryBlobStore::new();                 // swap for S3Store / FsStore in production
    let store = Prefixed::new(inner, "tenants/acme")?;  // keys below are relative to the tenant
    let key = BlobKey::new("docs/readme.md")?;
    let meta = store
        .put(&key, Body::bytes(Bytes::from_static(b"# hi")), PutOptions { content_type: Some("text/markdown".into()), ..Default::default() })
        .await?;
    assert_eq!(meta.size, 4);

    let ticket = store
        .upload_ticket(&key, Duration::from_secs(300), UploadConstraints { max_size: Some(10 << 20), content_type: Some("text/markdown".into()) })
        .await?;                                        // ticket.url / ticket.method / ticket.headers for the browser
    tracing::info!(url = %mbr_blob_core::scrub_url(ticket.url.as_str()), "issued upload ticket");
    Ok(())
}
```

## Test adapter
`MemoryBlobStore::new()` (feature `mem`) implements `BlobStore`, `Presign` and `HealthCheck`; `MemoryBlobStore::with_clock(Arc<dyn Clock>)` pins presign expiries and `max_size(n)` forces `TooLarge`. Every adapter runs `mbr_store_testkit::blob_store_conformance!` (15 rows: round-trips, ranges, paged listing, copy, prefix deletion, 20 MiB streaming, key rejection before I/O, health) and `presign_conformance!` (3 rows incl. signature scrubbing).
