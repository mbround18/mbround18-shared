# mbr-auth-oauth

GitHub and Discord login via OAuth 2.0 authorization code + PKCE, mapped onto `mbr_auth_core::IdentityProvider`.

```toml
[dependencies]
mbr-auth-oauth = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).

Opt-in GitHub org/team and Discord guild/role mapping: [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md#roles-and-groups).
