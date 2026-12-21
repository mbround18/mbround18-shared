# mbr-auth-oidc

OIDC adapter for `mbr-auth-core`: discovery, PKCE login, refresh and end-session, with an HTTP client locked to the issuer's origin.

```toml
[dependencies]
mbr-auth-oidc = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).

Keycloak (realm roles, client roles, groups) and Google presets: [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md).
