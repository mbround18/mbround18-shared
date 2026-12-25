# mbr-blob-s3

S3-compatible `BlobStore` and `Presign` over `object_store`: `S3_*` configuration, multipart uploads, presigned GET/PUT, scrubbed errors, and (feature `bucket-admin`) bucket bootstrap and CORS.

```toml
[dependencies]
mbr-blob-s3 = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3", features = ["bucket-admin"] }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).
