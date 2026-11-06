# Security review: 006-auth (T094)

**Date**: 2026-11-06. **Scope**: `crates/mbr-auth-*`, `mbr-github-app`, `mbr-k8s-auth`, non-test
code. Method: grep passes listed below plus a read of every hit; the lint gate (`unwrap_used`,
`expect_used` as warnings under `-D warnings`) backs the first row.

| # | Check | Command / evidence | Result |
|---|---|---|---|
| 1 | No `unwrap()` / `expect()` outside `#[cfg(test)]` | `grep -rnE '\.(unwrap\|expect)\(' crates/mbr-auth-*/src …` | PASS. Hits are in `#[cfg(test)]` modules (`recovery.rs`, `token.rs`, `passkeys/mod.rs`, `identity.rs`), doc examples in `lib.rs` headers, and the const `NonZeroUsize::new(10_000).unwrap()` evaluated at compile time. |
| 2 | No `Debug` derive exposing a secret | `grep -rnE 'derive\(.*Debug' -A3 … \| grep -iE 'secret\|token\|private_key'` | PASS. Secrets are `SecretString` / `SecretBox` (redacted `Debug`); `TokenCell`, `Impersonation`, `OidcConfig`, `GitHubAppConfig` implement `Debug` by hand with `finish_non_exhaustive()`; `ServiceAccountToken` derives over the redacting `TokenCell`. |
| 3 | No `println!` / `eprintln!` / `dbg!` | `grep -rnE 'println!\|eprintln!\|dbg!' …` | PASS. Zero hits outside tests. |
| 4 | No `SameSite=None` | `grep -rniE 'samesite.*none\|SameSite::None'` | PASS. `SameSite::{Lax, Strict}` only; CSRF cookie fixed to `Strict`. |
| 5 | No HMAC JWT algorithms | `grep -rnE '"HS(256\|384\|512)"\|Algorithm::HS'` | PASS. `ALLOWED_ALGS` = RS256, ES256; the `HS256` string appears only in `tests/forgery.rs` as a rejected forgery. |
| 6 | Session tokens stored hashed only | `session_store_conformance!` row "plaintext token never stored"; `DebugDump` of each store | PASS on memory, SQLite, Postgres (`tests/conformance.rs` in each store crate). |
| 7 | Cookies `__Host-`, `Secure`, `HttpOnly` | `crates/mbr-auth-axum/src/cookie.rs`, `tests/cookies.rs` | PASS. `CookieConfig::from_public_origin` rejects non-`https` origins except loopback. |
| 8 | PKCE S256 + state + nonce on every login | `mbr-auth-oidc/src/provider.rs`, `mbr-auth-oauth/src/{github,discord}.rs`; `provider_conformance!` rows | PASS. Mismatch → 403 `invalid_state`. |
| 9 | Provider HTTP clients origin-locked, bounded | `OriginLockedClient` (`MAX_BODY_BYTES` 1 MiB, `TIMEOUT` 10 s), `OAuthClient` | PASS. Opt-out `OIDC_ORIGIN_LOCKED=false` documented in `docs/guides/auth.md`. `mbr-github-app` uses a plain client pinned to `GITHUB_API_URL` (deviation noted in Phase 8). |
| 10 | JWKS fetch budget | `tests/jwks_cache.rs`: zero fetches on a cached kid, one fruitless fetch per 60 s, 64 KiB cap | PASS (SC-004 half). |
| 11 | Constant-time comparisons | `mbr_auth_core::ct_eq` used by `csrf`, `webhooks::verify`, recovery-code consume | PASS. No `==` on secrets or signatures. |
| 12 | Webhook bodies / signatures never logged | grep `tracing::` in `mbr-auth-webhooks` and `mbr-auth-axum/src/webhooks.rs` | PASS. Events carry scheme and outcome only. |
| 13 | Passkey hardening | UV required by default, resident key required, counter regression → `credential_cloned`, last credential protected, recovery codes hashed | PASS. Single opt-out `danger_user_verification_preferred` / `PASSKEY_DANGER_UV_PREFERRED`, consequence documented. |
| 14 | Key files refuse group/world permissions | `mbr-k8s-auth/src/secret_key.rs` `InsecurePermissions` | PASS. |
| 15 | Crypto dependency tree | `cargo tree -d -e normal`: no `openssl`, no `aws-lc-rs`, no `ring` top-level duplicates; `rustls 0.23` single version | PASS. Duplicate `sha2`/`hmac`/`rsa`/`p256` *versions* (0.10 ↔ 0.11, 0.9 ↔ 0.10-rc) come from `webauthn-rs-core` vs `jsonwebtoken`; `cargo deny` reports them as warnings, not errors. Revisit when `webauthn-rs-core` moves to RustCrypto 0.11. |
| 16 | `cargo deny` advisories | `make deny` exit 0 | PASS. Ignored advisories for `rsa`/`crypto-bigint` are listed in `deny.toml` with reasons (Phase 1 note). |
| 17 | Every `danger_*` opt-out documented with consequence | `grep -rnE 'pub fn danger_'` → one hit | PASS. `docs/guides/auth.md` "Every opt-out and its consequence". |

## Findings

No blocking findings. Two notes carried into the final report:

- Duplicate RustCrypto generations (row 15) double the audit surface of `sha2`/`hmac`/`rsa`;
  not fixable here without forking `webauthn-rs-core`.
- `mbr-github-app` is not origin-locked by type (row 9); the client is only ever handed
  `GITHUB_API_URL`-relative paths, so the exposure is a code-review invariant rather than a type.
