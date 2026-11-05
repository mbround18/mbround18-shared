# Contract: JWT verification (`mbr-auth-jwt`)

## Algorithm allowlist

`ALLOWED_ALGS = [RS256, RS384, RS512, ES256, ES384, PS256, PS384, PS512]`. Everything else (`none`, `HS*`, `EdDSA`, `ES512`, unknown) is rejected with `JwtError::Invalid("alg_not_allowed")` **before** any key lookup or network activity. The header `alg` must additionally equal the selected JWK's `alg` when the JWK declares one, and must be compatible with its `kty` (`RSA` for RS/PS, `EC` with matching `crv` for ES) — mismatch → `Invalid("alg_not_allowed")`. There is no `danger_*` opt-in for symmetric algorithms; `EdDSA` can be added to the allowlist in a later change if a sibling needs it.

## JWKS cache (`JwksCache`)

State: `keys: Vec<Jwk>`, `fetched_at: Option<SystemTime>`, `last_miss_fetch_at: Option<SystemTime>`, `fetch_count`.

`key_for(kid, alg)` algorithm (clock injected):
1. If `fetched_at` is `None` → fetch (first use).
2. Else if `now - fetched_at >= soft_age` (15 min) → fetch; on failure keep the old set and continue.
3. Select: with `kid`, the key whose `kid` equals it; without `kid`, the single key without `kid` (if exactly one exists; if several, `Invalid("unknown_kid")`).
4. If no key matched and `last_miss_fetch_at` is `None` or `now - last_miss_fetch_at >= fruitless_fetch_every` (60 s) → record `last_miss_fetch_at = now`, fetch, select again.
5. Still none → `Invalid("unknown_kid")`.

Fetch rules: `GET jwks_url` through `JwksFetch`; 10 s timeout; body > 1 MiB → `JwksUnavailable`; non-2xx → `JwksUnavailable`; body must parse as `{"keys": [...]}`; keys with unsupported `kty`/`alg` are dropped with a `warn` (not an error). A failed fetch never clears `keys`. All fetches run in span `auth.jwks_fetch` with `http.url`, `auth.issuer`, `jwks.key_count`. Concurrent callers share one in-flight fetch (`tokio::sync::Mutex` around the fetch; readers use `RwLock`).

Pinned tests (`crates/mbr-auth-jwt/tests/jwks_cache.rs`, all with `FakeClock` and the fetch-counting `FakeProvider`):
- fresh cache, known kid, age 14 min → 0 extra fetches (US3 AS1)
- unknown kid twice within 60 s → exactly 1 fetch, both `Invalid("unknown_kid")` (AS2)
- `rotate_keys()` then new-key token → 1 fetch, verifies; old key still present in the IdP's set still verifies (AS3)
- fetch returns 500 after soft age → old keys kept, known kid verifies (AS4)
- JWKS with one kid-less key and token without kid → selected; two kid-less keys → `unknown_kid` (edge case)

## `IdTokenVerifier::verify(id_token, expected_nonce)`

Validation (via `jsonwebtoken::Validation` plus post-checks):
- `alg` per allowlist; key via `JwksCache`.
- `iss == cfg.issuer` (string equality on the normalised issuer URL without trailing slash).
- `aud` contains `cfg.client_id`; when `aud` has more than one value, `azp` must be present and equal `client_id`.
- Required claims: `exp`, `iss`, `aud`, `sub`, `iat`.
- `exp > now - leeway`, `nbf <= now + leeway` when present, `iat <= now + leeway`. `leeway` default 60 s, clamped to ≤ 300 s at construction (`Config` error above); `exp` validation can never be disabled.
- `nonce` present and `ct_eq(nonce, expected_nonce)`; absent → `Invalid("nonce")`.
- Returns the claims map; the route layer passes it to `map_identity`.

Error reasons (`JwtError::Invalid(&'static str)`): `malformed`, `alg_not_allowed`, `unknown_kid`, `signature`, `expired`, `not_yet_valid`, `issuer`, `audience`, `azp`, `nonce`, `missing_claim`. The reason is logged at `debug` and surfaces in the HTTP body only as `code: invalid_token`.

## `AccessTokenVerifier::verify(bearer)`

- Same algorithm, key, `iss`, time and required-claim rules (`exp`, `iss`, `aud`, `sub`; `iat` optional; `nonce` not checked).
- `aud` must contain `cfg.resource` (string compare against the resource URL as configured; also accepts the URL without trailing slash).
- Scopes: union of `scope` (space-separated string or array of strings) and `scp` (same encodings). `required_scopes` ⊄ scopes → `JwtError::Forbidden("insufficient_scope")`.
- Returns `AccessClaims { subject, scopes, client_id: azp or client_id claim, expires_at, raw }`.

### `challenge(failure) -> String` (value for `WWW-Authenticate`)

| Situation | Value |
|---|---|
| no token (`Missing`) | `Bearer resource_metadata="<cfg.resource_metadata>"` |
| `Invalid(reason)` | `Bearer resource_metadata="<url>", error="invalid_token", error_description="<reason>"` |
| `Forbidden(_)` | `Bearer resource_metadata="<url>", error="insufficient_scope", scope="<required scopes space-joined>"` |

Status mapping via `ApiError`: `Missing` 401, `Invalid` 401, `Forbidden` 403, `JwksUnavailable` 502 (`upstream_unavailable`, no `WWW-Authenticate`). The 011-mcp layer uses `verify` + `challenge` directly; `mbr-auth-axum` exposes `BearerLayer<F>` that does this for any router.

## Forgery suite (`FakeProvider::forge`, SC-003)

Every forgery MUST be rejected by both verifiers with the reason shown; the suite runs offline in < 5 s.

| Forgery | `IdTokenVerifier` | `AccessTokenVerifier` |
|---|---|---|
| `AlgNone` | `alg_not_allowed` | `alg_not_allowed` |
| `Hs256` (signed with the client secret) | `alg_not_allowed` | `alg_not_allowed` |
| `WrongKey` (valid RS256, unpublished key, published kid) | `signature` | `signature` |
| `UnknownKid` | `unknown_kid` (exactly one fetch) | `unknown_kid` |
| `WrongAud` | `audience` | `audience` |
| `WrongNonce` | `nonce` | n/a (ignored) |
| `Expired` (`exp = now - 120 s`) | `expired` | `expired` |
| `NbfFuture` (`nbf = now + 120 s`) | `not_yet_valid` | `not_yet_valid` |
| `WrongIssuer` | `issuer` | `issuer` |
| `MultiAudNoAzp` | `azp` | n/a |
| `MissingSub` | `missing_claim` | `missing_claim` |
| valid, `exp = now - 30 s` (inside leeway) | accepted | accepted |

## Signing helper (`mbr_auth_jwt::sign::rs256`)

Used by `mbr-github-app` and the testkit only. Takes `SecretBox<Vec<u8>>` PEM (PKCS#1 or PKCS#8), returns the compact JWT as `SecretString`. Never logs the key; `Debug` of the config redacts it.
