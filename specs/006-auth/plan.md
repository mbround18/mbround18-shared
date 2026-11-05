# Implementation Plan: Authentication & Authorization Crates

**Branch**: `006-auth` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)
**Input**: Feature specification from `/specs/006-auth/spec.md`

## Summary

Deliver the `mbr-auth-*` family: a vendor-free core (`Identity`, `IdentityProvider`, `SessionStore`, PKCE, token hashing, claims→roles mapping, CSRF, passkey/recovery ports, memory stores), a hardened JWT verifier with a slam-style JWKS cache, OIDC and GitHub/Discord login adapters, Postgres and SQLite store adapters (sqlx, embedded migrations, fathom keel compatible), axum glue (`__Host-` cookies, `SessionUser`/`CsrfLayer`/`Credential`/`PrincipalLayer`, ready-made `/auth/*` routes, optional tower-sessions bridge), webauthn-rs passkey ceremonies with recovery codes, HMAC webhook verification, a GitHub App token minter, k8s impersonation helpers, and a testkit whose `FakeProvider`, forgery suite, `SoftAuthenticator` and three conformance macros run against every adapter. Everything is hardened by default; every weaker path is opt-in and spelled `danger_*`. Passwords are out of scope (FR-038).

## Technical Context

**Language/Version**: Rust, edition 2024, MSRV 1.99.1 (`rust-version` in the workspace `Cargo.toml`); `#![forbid(unsafe_code)]`, `clippy::pedantic` + `clippy::nursery`, `unwrap_used`/`expect_used` denied outside `#[cfg(test)]`.
**Primary Dependencies** (all `workspace = true`):
- `openidconnect = "4"` (`features = ["reqwest"]`, `default-features = false` + `rustls-tls`) — discovery, PKCE, nonce, `ProviderMetadataWithLogout`; client built with `redirect(Policy::none())`.
- `oauth2 = "5"` — GitHub/Discord code flow with PKCE S256.
- `jsonwebtoken = "10"` with `features = ["rust_crypto"]`, `default-features = false` — chosen over 9 because 10 lets us pin a pure-Rust backend and exposes `DecodingKey::from_jwk` for EC/RSA uniformly; it is the version openidconnect 4 and audit-mcp already resolve to, so one copy ends up in the tree (research R3).
- `webauthn-rs = "0.5"` with `features = ["danger-allow-state-serialisation"]` — **enabled**: ceremony state must survive across two HTTP requests and across replicas, so it is stored (serialised) in `auth_challenges`; the flag only unlocks `Serialize`/`Deserialize` on the state types and we never expose it to clients (research R13). `webauthn-rs-proto 0.5` for wire types; `webauthn-authenticator-rs 0.5` (`softpasskey`) in the testkit.
- `subtle = "2"` (`ct_eq`), `sha2 = "0.10"`, `hmac = "0.12"`, `rand = "0.9"` (`OsRng` via `RandomSource`), `secrecy = "0.10"` (`SecretString`, `SecretBox`), `base64 = "0.22"`, `uuid = "1"` (`v4`, `serde`), `url = "2"`, `serde`/`serde_json`, `thiserror = "2"`, `tracing = "0.1"`, `tokio = "1"`, `time = "0.3"`.
- `tower-sessions = "0.14"` — optional, feature `tower-sessions` in `mbr-auth-axum` only.
- `sqlx = "0.9"` (`runtime-tokio`, `tls-rustls`, `postgres` | `sqlite`, `migrate`, `time`, `json`, `uuid`). **Assumption**: 0.9 is on crates.io at implementation time; otherwise T001 pins `0.8` and the plan is unchanged (same API surface for what we use).
- `reqwest = "0.12"` (`default-features = false`, `rustls-tls`, `json`) — one shared client type; `OriginLockedClient` wraps it.
- `axum = "0.8"`, `tower = "0.5"`, `http = "1"`, `axum-extra = "0.10"` (`typed-header` only).
- Dev: `wiremock = "0.6"`, `testcontainers = "0.23"` + `testcontainers-modules` (postgres) behind `integration`, `tokio-test`, `insta` is NOT used (JSON asserted structurally).
- Sibling crates: `mbr-config` (002: `Lookup`, `env::secret`, `DatabaseConfig`, `StartError`), `mbr-errors` (003: `ApiError`), `mbr-health` (`HealthCheck`), `mbr-testkit` (`Clock`, `FakeClock`, `RandomSource`, `FakeRandom`), `mbr-testkit-http`, `mbr-server` (005: `Hardening`, `RateLimitLayer`, `OriginPolicy` — used by the example only; `mbr-auth-axum` does not depend on `mbr-server`).

**Storage**: PostgreSQL (primary, `auth_*` tables, `authz_epoch` per user) and SQLite (WAL, same schema with type substitutions) through sqlx; in-memory reference store in core (`mem` feature, default on).
**Testing**: `cargo test --workspace`; conformance macros (`provider_conformance!`, `session_store_conformance!`, `passkey_store_conformance!`) from `mbr-auth-testkit` invoked by every adapter; wiremock issuer; `FakeClock`/`FakeRandom` injected everywhere; testcontainers Postgres behind `--features integration`; forgery suite (SC-003) offline < 5 s.
**Target Platform**: Linux servers (axum), any `tokio` host; `wasm32` not targeted for these crates (core compiles without tokio, but it is not a goal).
**Project Type**: Cargo workspace library crates under `crates/`, example binary under `apps/`.
**Performance Goals**: `SessionManager::resolve` ≤ 1 store round-trip on the hot path (touch coalesced to once per 60 s); JWT verification zero network calls when the kid is cached (SC-004); JWKS unknown-kid storms ≤ 1 fetch/60 s.
**Constraints**: no `unsafe`; no `unwrap`/`expect` outside tests; tokens and secrets only ever as `SecretString`/`SecretBox`; all compares of secrets constant-time; cookies `__Host-` + `Secure` + `HttpOnly`; UV required; alg allowlist, no symmetric algs ever; opt-outs are `danger_*`; no HTTP-framework types in core/jwt/oidc/oauth/passkeys crates.
**Scale/Scope**: 12 crates (see Complexity Tracking), ~60 public types, 14 HTTP routes, 6 SQL tables, 3 conformance suites, 2 guides.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-auth-core` depends on no vendor, HTTP, DB or crypto-provider crate beyond `sha2`/`subtle`/`rand`/`secrecy`; every I/O concern is a trait (`IdentityProvider`, `SessionStore`, `UserDirectory`, `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore`, `JwksFetch`, `DeliveryDedupe`) with a `mem` implementation; axum, sqlx, openidconnect, webauthn-rs each live in their own adapter crate. Crate count justified below. |
| II. llms.md fragment | PASS | Every crate ships `llms.md` with the six H2 sections in order; `make llms-check` validates; tasks T083–T091. |
| III. Builder-first APIs | PASS | `OidcConfig::builder`, `AuthState::builder`, `SessionPolicy::builder`, `PasskeyConfig::builder`, `CsrfConfig`, `CookieConfig`; `*_from_env` constructors layer on 002 `Lookup`. |
| IV. Edition 2024 / MSRV 1.99.1 / no unsafe | PASS | Workspace lints inherited; `#![forbid(unsafe_code)]` in every `lib.rs`. |
| V. Native async traits | PASS | All ports use `async fn` in traits; `dyn`-compat wrappers (`DynIdentityProvider`, `DynSessionStore`) exist only at the `Arc<dyn>` boundary inside `AuthState`. |
| VI. thiserror `#[non_exhaustive]` | PASS | `AuthError`, `StoreError`, `JwtError`, `OidcError`, `OAuthError`, `CsrfError`, `WebhookError`, `K8sAuthError`, `RefreshError` all `#[non_exhaustive]` with `code()`; HTTP mapping via `From<AuthError> for ApiError` in `mbr-auth-axum` only. |
| VII. Secrecy end to end | PASS | `SecretString` for tokens, client secrets, refresh tokens, webhook secrets, PEM keys, SA tokens; `Debug` redacts; `Set-Cookie`/`Authorization` headers marked sensitive; exposed only at the HTTP/DB boundary. Flag: refresh tokens are stored plaintext at rest (research R23) exactly as fathom keel does; encryption-at-rest is a follow-up. |
| VIII. Feature flags gate adapters | PASS | `mbr-auth-core` default `mem`; `mbr-auth-axum` features `oidc`, `oauth-github`, `oauth-discord`, `passkeys`, `postgres`, `sqlite`, `tower-sessions` (default `oidc`); stores feature `integration`; `mbr-auth-jwt` feature `reqwest` (default); testkit `wiremock`, `passkeys`, `http`. |
| IX. TDD + conformance suites | PASS | Suites written before adapters (tasks ordered so); each adapter invokes the macro; `FakeClock`/`FakeRandom` injected; wiremock for network; testcontainers behind `integration`. |
| X. Observability | PASS | `tracing` spans named in contracts; no secret ever a span field; `HealthCheck` for both SQL stores and for `JwksCache` (`auth-jwks`). |
| XI. Repo hygiene | PASS | Makefile targets unchanged; CI jobs from 001 cover new crates automatically (workspace-wide); `integration` job added for stores. |

Post-design re-check: PASS. The only item needing a user decision is SameSite policy (research R1) and the twelve-crate count (R24); both are flagged, neither violates a principle.

## Project Structure

### Documentation (this feature)

```text
specs/006-auth/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── identity-provider.md
│   ├── session-store.md
│   ├── http-routes.md
│   ├── passkeys.md
│   ├── csrf.md
│   ├── verifiers.md
│   └── testkit.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/
├── mbr-auth-core/                      # ports, pure logic, memory stores (features: mem [default])
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  identity.rs  provider.rs  pkce.rs  token.rs  ct.rs  claims.rs  csrf.rs
│   │   error.rs  challenge.rs  recovery.rs
│   │   session/{mod.rs, store.rs, policy.rs, manager.rs, mem.rs}
│   │   passkeys/{mod.rs, mem.rs}
│   └── tests/{pkce_vector.rs, claims_mapping.rs, csrf_table.rs, session_manager.rs, conformance.rs}
├── mbr-auth-jwt/                       # JWKS cache + ID/access token verifiers + rs256 signer (features: reqwest [default])
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  algs.rs  jwks.rs  id_token.rs  access_token.rs  sign.rs  error.rs  health.rs
│   └── tests/{jwks_cache.rs, forgeries.rs, access_token.rs}
├── mbr-auth-oidc/                      # openidconnect 4 adapter (features: origin-locked [default])
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  config.rs  discovery.rs  manual.rs  provider.rs  origin_locked.rs  error.rs
│   └── tests/{conformance.rs, discovery.rs, origin_locked.rs}
├── mbr-auth-oauth/                     # GitHub + Discord adapters (features: github, discord [both default])
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  config.rs  github.rs  discord.rs  error.rs
│   └── tests/{conformance_github.rs, conformance_discord.rs, gating.rs}
├── mbr-auth-store-postgres/            # sqlx Postgres adapter (features: integration)
│   ├── Cargo.toml  README.md  llms.md
│   ├── migrations/0001_auth_sessions.sql  0002_auth_passkeys.sql  compat/fathom_keel_to_mbr.sql
│   ├── src/lib.rs  session.rs  users.rs  challenge.rs  passkeys.rs  recovery.rs  health.rs  error.rs  testing.rs
│   └── tests/{conformance.rs, keel_compat.rs}
├── mbr-auth-store-sqlite/              # sqlx SQLite adapter
│   ├── Cargo.toml  README.md  llms.md
│   ├── migrations/0001_auth_sessions.sql  0002_auth_passkeys.sql
│   ├── src/lib.rs  session.rs  users.rs  challenge.rs  passkeys.rs  recovery.rs  health.rs  error.rs
│   └── tests/conformance.rs
├── mbr-auth-axum/                      # cookies, extractors, layers, routes, tower-sessions bridge
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  cookie.rs  state.rs  extract.rs  error.rs  bearer.rs  tower_sessions.rs
│   │   layers/{mod.rs, csrf.rs, principal.rs}
│   │   routes/{mod.rs, login.rs, callback.rs, logout.rs, me.rs, passkeys.rs, recovery.rs}
│   └── tests/{cookies.rs, extractors.rs, csrf_layer.rs, login_flow.rs, passkey_flow.rs, bearer.rs, tower_sessions.rs}
├── mbr-auth-passkeys/                  # webauthn-rs ceremonies, recovery codes
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  config.rs  ceremonies.rs  error.rs
│   └── tests/{ceremonies.rs, config_validation.rs}
├── mbr-auth-webhooks/                  # HMAC schemes, rotation window, delivery dedupe
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  scheme.rs  secrets.rs  verify.rs  dedupe.rs  error.rs
│   └── tests/{vectors.rs, rotation.rs, dedupe.rs}
├── mbr-github-app/                     # App JWT minter + installation token cache
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  config.rs  jwt.rs  installation.rs  error.rs
│   └── tests/{jwt.rs, installation_cache.rs}
├── mbr-k8s-auth/                       # TokenCell, SA token, impersonation layer, get_secret_key
│   ├── Cargo.toml  README.md  llms.md
│   ├── src/lib.rs  token_cell.rs  sa_token.rs  impersonate.rs  secret_key.rs  error.rs
│   └── tests/{token_cell.rs, impersonate.rs}
└── mbr-auth-testkit/                   # FakeProvider, forgeries, wiremock issuer, SoftAuthenticator, conformance macros
    ├── Cargo.toml  README.md  llms.md
    ├── test_keys/{rsa_2048.pem, rsa_2048_alt.pem, ec_p256.pem, github_app.pem}
    ├── src/lib.rs  fake_provider.rs  claims.rs  keys.rs  wiremock_issuer.rs  soft_authenticator.rs  jar.rs
    │   conformance/{mod.rs, provider.rs, session_store.rs, passkey_store.rs}
    └── tests/self_test.rs

apps/example-service/                   # 001/005 example gains auth wiring
├── src/auth.rs                         # AuthState::builder(...) + routes + protected /api/me
└── tests/auth.rs                       # SessionJar login → /api/me → logout

docs/guides/auth.md                     # adoption guide (OIDC, passkeys, stores, bearer)
docs/guides/auth-migration.md           # per-repo checklists (fathom keel/depths, slam, viki, nats-map, audit-mcp, gh-audit)
```

**Structure Decision**: Library crates under `crates/`, binaries under `apps/` per constitution and 001. Twelve crates instead of the nine in the brief — the spec itself names `mbr-auth-jwt`, `mbr-auth-store-postgres` and `mbr-auth-store-sqlite` (FR-009, FR-020–FR-022); see Complexity Tracking.

## Phase 0: Research

Output: [research.md](research.md) — 26 numbered decisions. Items flagged for the user: **R1** SameSite Lax (session) / Strict (CSRF cookie); **R23** refresh tokens plaintext at rest (keel parity); **R24** twelve crates and the `mbr-auth-store-*` naming.

## Phase 1: Design

Outputs: [data-model.md](data-model.md) (all public types, traits, SQL for both engines, state machines, error codes), [contracts/](contracts/) (seven contracts), [quickstart.md](quickstart.md). Agent context file is not updated by this plan (no `.specify/scripts` present in the repo yet); the llms.md fragments serve that role per constitution II.

## Complexity Tracking

| Violation / tension | Why it is needed | Simpler alternative rejected because |
|---|---|---|
| 12 crates for one feature (principle I asks for the fewest crates that keep the core vendor-free) | Each adapter brings a heavy, independently-versioned dependency tree (openidconnect+reqwest, oauth2, sqlx-postgres, sqlx-sqlite, axum, webauthn-rs, tower). A consumer that only verifies bearer tokens (audit-mcp) must not compile sqlx or webauthn-rs; a passkey-only admin (offroad) must not compile openidconnect. Crate boundaries are the only mechanism that guarantees that; feature flags inside one crate still force a single `Cargo.lock` resolution and leak optional deps into `cargo doc`/MSRV checks. | **Merge jwt into core**: core would gain `jsonwebtoken` + `reqwest`, breaking "no vendor deps" for every consumer. **Merge oidc + oauth**: openidconnect and oauth2 are different crates with different client types; GitHub/Discord users (viki, valheim) have no OIDC issuer. **One `mbr-auth-store` crate with `postgres`/`sqlite` features**: sqlx compiles both drivers' macros when both features are on in any workspace member, doubling build time for every sibling; separate crates also keep the embedded `migrations/` directories distinct. **Merge webhooks / github-app / k8s-auth into one `mbr-auth-misc`**: these have disjoint consumers (keel vs gh-audit vs slam) and disjoint deps (hmac vs jsonwebtoken+reqwest vs tower+kube); the agent research recommended the split and the spec enumerates them. |
| Three conformance macros instead of one | Session and passkey stores are separately optional (a deployment may have OIDC without passkeys); a provider suite needs a `FakeProvider` + clock and has nothing in common with a store suite. | One macro would force every store to implement passkey ports. |
| `UserDirectory` and `ChallengeStore` ports not in the spec | Passkey login has no IdP to produce an `Identity`; the OIDC `PendingLogin` and the two passkey ceremonies all need a server-side, single-use, TTL'd blob. One unified table/port covers all three. | Keeping `PendingLogin` in a signed cookie would require a cookie-signing key that the spec does not provision and would break on multi-replica passkey ceremonies. |
| Passkey store traits live in core, not in `mbr-auth-passkeys` | Core's `MemoryAuthStore` must implement them so a single memory adapter satisfies all suites; placing the traits in the passkeys crate would make core depend on webauthn-rs or create a cycle. | Separate `MemoryPasskeyStore` in the passkeys crate would duplicate the memory-store pattern and complicate `AuthState` wiring. |
