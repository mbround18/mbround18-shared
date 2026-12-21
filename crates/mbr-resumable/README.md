# mbr-resumable

Resumable, out-of-order chunked uploads that survive reloads and device changes. Clients send CRC-checked chunks in any order; the server stages them on disk, reports what has arrived, and hands the finished file to a store (any `mbr-blob-core` `BlobStore`) exactly once, retrying with backoff.

```toml
[dependencies]
mbr-resumable = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["axum", "blob"] }
```

```rust
use axum::Router;
use mbr_resumable::{BlobStoreSink, Uploads, router};

let uploads = Uploads::builder("/var/lib/app/uploads", BlobStoreSink::new(blobs))
    .chunk_size(1 << 20)
    .build()?;
let app: Router = Router::new().nest("/api/uploads", router(uploads));
```

The browser side is `@mbround18/offline`. See [`llms.md`](llms.md), the protocol in [`specs/014-offline-sync/contracts/resumable-http.md`](../../specs/014-offline-sync/contracts/resumable-http.md) and [`docs/guides/offline.md`](../../docs/guides/offline.md).
