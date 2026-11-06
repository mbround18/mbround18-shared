# mbr-auth-axum

Everything an axum service needs to log users in: cookie session layer, CSRF enforcement, identity extractors and the `/auth/*` router over any provider and store.

```toml
[dependencies]
mbr-auth-axum = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
