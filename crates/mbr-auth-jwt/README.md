# mbr-auth-jwt

Verify JWTs issued by an OIDC provider: cached JWKS with soft/hard refresh rules, strict `alg` allow-list, issuer/audience/time checks, and a `HealthCheck` for the key cache.

```toml
[dependencies]
mbr-auth-jwt = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
