# mbr-blob-fs

Filesystem `BlobStore`: atomic temp+fsync+rename writes, 0700/0600 modes, metadata sidecars, write-once mode and root-escape protection.

```toml
[dependencies]
mbr-blob-fs = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).
