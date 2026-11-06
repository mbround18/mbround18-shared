## Purpose
JWT verification for ID tokens and OAuth access tokens against a JWKS with cached rotation: `JwksCache` (one fetch per unknown `kid`, refresh when a key is older than `soft_age` 15 min, at most one fruitless fetch per minute, 64 KiB cap, `JwksHealth` for `/readyz`), `IdTokenVerifier` (iss, aud/azp, exp/iat/nbf with bounded leeway, nonce), `AccessTokenVerifier` + `AccessClaims` (RFC 9068 `aud` = resource, `scope`, RFC 6750 `WWW-Authenticate` challenges with `resource_metadata`), and `ALLOWED_ALGS` = RS256 and ES256 only. `alg=none`, HS*, unknown kid, wrong key, wrong audience and expired tokens map to `JwtError` codes.

## When not to use
- Do not use for session cookies; sessions are opaque tokens in `mbr-auth-core`. JWTs are for identity providers and resource servers.
- Do not mint tokens here except in tests (`sign` module); `mbr-github-app` mints GitHub App JWTs.
- Do not raise `MAX_LEEWAY` (5 min) or add algorithms; the allow-list is the forgery defence.
- Do not call the verifier on every request without the cache in an `Arc`; the cache is the fetch budget.

## Features
- `reqwest` (default): `ReqwestFetch`, an HTTPS `JwksFetch` over the workspace `reqwest` (rustls).

## Environment
None read by the crate. Resource servers conventionally use `BEARER_ISSUER`, `BEARER_JWKS_URL`, `BEARER_RESOURCE` (defaults to `PUBLIC_ORIGIN`) and `BEARER_REQUIRED_SCOPES` as in `apps/example-service/src/auth.rs`.

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_jwt::{AccessTokenConfig, AccessTokenVerifier, JwksCache, JwksConfig, ReqwestFetch};
use mbr_testkit::{Clock, SystemClock};
use url::Url;

fn verifier(issuer: Url, jwks: Url, resource: Url) -> mbr_auth_jwt::Result<AccessTokenVerifier<ReqwestFetch>> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let cache = Arc::new(JwksCache::new(
        JwksConfig::new(jwks, issuer.as_str()),
        ReqwestFetch::new()?,
        clock.clone(),
    ));
    AccessTokenVerifier::new(
        AccessTokenConfig::new(issuer, resource).required_scopes(["mcp"]),
        cache,
        clock,
    )
}
// Per request: verifier.verify(bearer).await → AccessClaims { sub, scope, .. } or JwtError;
// on failure answer 401/403 with `WWW-Authenticate: ` + verifier.challenge(Some(&err)).
// Register `JwksHealth::new(cache)` as a soft health check; `cache.stats()` for metrics.
```
`mbr_auth_axum::BearerLayer::new(Arc::new(verifier))` does the per-request part and exposes `BearerClaims`.

## Test adapter
`FakeProvider` (mbr-auth-testkit) implements `JwksFetch` with zero latency and counts fetches (`fetch_count()`), mints ID tokens for staged claims and `forge(claims, Forgery::{AlgNone, WrongKey, UnknownKid, WrongAudience, Expired, ..})`. `rsa_test_key()` / `ec_test_key()` are the fixed signing keys; `rotate_keys()` adds `rsa-2`. `tests/jwks_cache.rs` asserts SC-004: zero fetches on a cached kid.
