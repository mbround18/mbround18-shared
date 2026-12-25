# mbr-auth-store-mongo

MongoDB adapter for the `mbr-auth-core` session, user and challenge stores, built on `mbr-store-mongo`, with a `HealthCheck`. Passkeys and recovery codes are not implemented yet.

```toml
[dependencies]
mbr-auth-store-mongo = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
