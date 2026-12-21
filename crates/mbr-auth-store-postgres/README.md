# mbr-auth-store-postgres

`sqlx` postgres adapter implementing every `mbr-auth-core` store port, with embedded migrations and a `HealthCheck`.

```toml
[dependencies]
mbr-auth-store-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
