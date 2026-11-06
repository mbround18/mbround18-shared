# mbr-seal

Envelope encryption at rest (MS1): XChaCha20-Poly1305 with AAD bound to table, row and tenant, versioned master keys.

```toml
[dependencies]
mbr-seal = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).
