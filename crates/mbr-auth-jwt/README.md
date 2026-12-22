# mbr-auth-jwt

Verify JWTs issued by an OIDC provider: cached JWKS with soft/hard refresh rules, strict `alg` allow-list, issuer/audience/time checks, and a `HealthCheck` for the key cache.

```toml
[dependencies]
mbr-auth-jwt = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.1" }
```

## What is in the box

- `JwksCache` — one cache per issuer. Soft refresh every 15 min, an immediate refetch on an unknown `kid` (at most once a minute), stale keys kept while the issuer is down. `stats()` and `refresh()` feed health checks and tests.
- `IdTokenVerifier` — OIDC ID tokens: issuer, audience (plus `azp` on multi-audience tokens), nonce, `exp`/`nbf`/`iat` with a leeway capped at 300 s.
- `AccessTokenVerifier` — OAuth 2.1 / RFC 9068 access tokens for a protected resource: audience is the resource URL (with or without trailing slash), scopes are the union of `scope` and `scp`, missing `required_scopes` is `Forbidden`. `challenge()` renders the `WWW-Authenticate: Bearer resource_metadata="…"` value MCP clients need.
- `JwksHealth` — a `HealthCheck` named `auth-jwks`: fetches on first use, `Down` while never fetched, `Degraded` once the keys are older than four soft ages.
- `sign::rs256` / `Rs256Key` — mint RS256 tokens from a `SecretBox` PEM (PKCS#1 or PKCS#8). Used by the GitHub App client; key material never appears in errors or `Debug`.

Every rejection is a `JwtError::Invalid(reason)` with a short stable reason (`alg_not_allowed`, `signature`, `unknown_kid`, `audience`, `nonce`, `expired`, …) and never echoes the token.

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
