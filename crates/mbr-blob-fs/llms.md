## Purpose
Filesystem `BlobStore` for development, single-node services and on-disk caches: `FsBlobStore::open(root)` (or `builder(root).write_once(true).dir_mode(0o700).file_mode(0o600).open()`) stores each key as a file under a canonicalised root, writes atomically (temp file in the same directory, fsync, rename, directory fsync) so a crash or a failing stream never leaves a partial object visible, keeps `content_type`/`cache_control` in a `<name>.mbrmeta` sidecar, refuses keys that resolve outside the root (symlinks included) and keys shaped like its own sidecar/temp files, and reports a weak etag `W/"<inode>-<size>-<mtime>"` (a strong BLAKE3 etag with the `digest` feature). `write_once` turns overwrites and copies onto existing keys into `AlreadyExists`. `HealthCheck` name `blob_fs` writes and removes a probe file.

## When not to use
- Do not use it behind more than one replica; files on one pod's volume are invisible to the others. Use `mbr-blob-s3`.
- Do not expect presigned URLs; `FsBlobStore` implements `BlobStore` only, not `Presign`.
- Do not point it at a directory shared with other writers; it treats every regular file under the root as an object and every `.mbrmeta` as its own metadata.
- Do not use it for millions of keys; `list` walks the directory tree into memory before paging.

## Features
- `digest`: `digest::{sha256_file, blake3_file, content_key}` for content-addressed layouts (`prefix/ab/cd/<hex>`) and BLAKE3 etags stored in the sidecar.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `BLOB_DIR` | unset | Conventional name for the root directory; read by the application (e.g. `example-service --blob-dir`), not by this crate |

## Wiring example
```rust
use mbr_blob_core::{BlobKey, BlobStore, Body, PutOptions};
use mbr_blob_fs::FsBlobStore;
use mbr_health::HealthChecks;

async fn demo() -> mbr_blob_core::Result<()> {
    let store = FsBlobStore::builder("/var/lib/app/blobs")
        .write_once(true)          // immutable artefacts: a second put is AlreadyExists
        .open()                    // mkdir -p 0700, canonicalise, must be a directory
        .await?;
    let key = BlobKey::new("reports/2026/q1.pdf")?;
    let meta = store
        .put(&key, Body::from(vec![0u8; 16]), PutOptions::default().content_type("application/pdf"))
        .await?;
    assert_eq!(meta.content_type.as_deref(), Some("application/pdf"));   // from the sidecar on head/get
    let _checks = HealthChecks::new().hard("blob", store.clone());        // Down when the root is gone or read-only
    Ok(())
}
```

## Test adapter
Open the store on `tempfile::tempdir()`; `tests/fs_conformance.rs` runs `mbr_store_testkit::blob_store_conformance!` plus write-once, partial-write, mode, escape (`..`, absolute, symlink out of root) and sidecar cases offline. For unit tests that only need a `BlobStore`, `mbr_blob_core::MemoryBlobStore` (feature `mem`) avoids the filesystem.
