## Purpose
S3-compatible `BlobStore` + `Presign` over `object_store` for AWS S3, MinIO, RustFS, Ceph RGW and R2: `S3Config::from_env()` reads `S3_*` (secrets via `mbr-config`, so `_FILE`/`_BASE64` work), `S3BlobStore::connect(cfg)` builds the client offline (path-style when an endpoint is set, `http://` only with `S3_ALLOW_HTTP`), `put` sends bodies ≤ 16 MiB in one request and streams larger or unknown-size bodies as 8 MiB multipart parts with 4 in flight (aborted on any failure), `if_none_match` maps to a conditional `PutMode::Create`, `presign_get`/`presign_put`/`upload_ticket` sign for `S3_PUBLIC_ENDPOINT` when set, every error message is scrubbed of query strings and `X-Amz-Signature`, and `HealthCheck` name `s3` lists one key within 2 s. `BucketPrefix` (`bucket/prefix/`) scopes all keys and listings.

## When not to use
- Do not use it for a dev box without Docker or an S3 clone; `mbr-blob-fs` needs only a directory.
- Do not run `ensure_bucket(true)`/`apply_cors` from request handlers; they are startup bootstrap calls that need `s3:CreateBucket`/`s3:PutBucketCORS`.
- Do not hand a `BlobError` `Debug` of a `Generic` error to users; it is scrubbed, but still names the host and bucket.
- Do not rely on `if_none_match` with multipart (> 16 MiB or unknown size); the create-only check there is a head before the upload, not an atomic condition.

## Features
- `bucket-admin`: `ensure_bucket(true)` (HeadBucket → CreateBucket, idempotent on 409) and `apply_cors(&[CorsRule])` (PutBucketCors) through SigV4-signed `reqwest` calls (`aws-sigv4`, `quick-xml`). Without it `ensure_bucket(false)` still works via a one-key list and the two admin calls return `Unsupported`.
- `integration`: Testcontainers-backed RustFS conformance tests (`make test-integration`); implies `bucket-admin`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `S3_BUCKET` | required | `bucket` or `bucket/prefix`; 3–63 chars `[a-z0-9.-]`, prefix follows `BlobKey` rules |
| `S3_ACCESS_KEY_ID` | required | Static access key |
| `S3_SECRET_ACCESS_KEY` (`_FILE`, `_BASE64`) | required | Static secret, never printed |
| `S3_ENDPOINT` | unset (AWS) | Custom endpoint URL for MinIO/RustFS/R2; enables path-style addressing |
| `S3_PUBLIC_ENDPOINT` | unset | Endpoint browsers reach; presigned URLs are signed for it |
| `S3_REGION` | `us-east-1` | Signing region |
| `S3_ALLOW_HTTP` | `false` | Required for an `http://` endpoint (development only) |
| `S3_PATH_STYLE` | `true` with an endpoint | Force path- or virtual-hosted-style requests |
| `S3_CORS_ORIGINS` | unset | Comma-separated origins for `default_cors()` (`GET,PUT,HEAD`, any header, `ETag` exposed, 3600 s) |

## Wiring example
```rust
use std::time::Duration;
use mbr_blob_core::{BlobKey, BlobStore, Body, Presign, PutOptions, UploadConstraints};
use mbr_blob_s3::{S3BlobStore, S3Config};
use mbr_health::HealthChecks;

async fn start() -> mbr_blob_core::Result<S3BlobStore> {
    let store = S3BlobStore::connect(S3Config::from_env()?)?;   // offline
    store.ensure_bucket(true).await?;                            // bucket-admin; `false` only checks
    store.apply_cors(&store.default_cors()).await?;              // from S3_CORS_ORIGINS
    let _checks = HealthChecks::new().hard("s3", store.clone());
    Ok(store)
}

async fn upload_flow(store: &S3BlobStore) -> mbr_blob_core::Result<()> {
    let key = BlobKey::new("uploads/u1/avatar.png")?;
    let ticket = store
        .upload_ticket(&key, Duration::from_secs(600), UploadConstraints { max_size: Some(5 << 20), content_type: Some("image/png".into()) })
        .await?;                                                 // PUT ticket.url with ticket.headers from the browser
    tracing::info!(url = %mbr_blob_core::scrub_url(&ticket.url), "ticket issued");
    store.put(&key, Body::from("server-side write"), PutOptions::default().create_only()).await?; // AlreadyExists if the client won
    Ok(())
}
```

## Test adapter
`mbr_blob_core::MemoryBlobStore` (feature `mem`) for unit tests; `mbr_store_testkit::containers::minio()` (feature `integration`) starts RustFS with credentials and `S3_BUCKET` `mbr-test` (call `ensure_bucket(true)` once); `tests/minio_integration.rs` runs `blob_store_conformance!` and `presign_conformance!` plus a 20 MiB multipart upload and a presigned PUT via `reqwest`. `tests/config.rs` and `tests/scrub.rs` run offline.
