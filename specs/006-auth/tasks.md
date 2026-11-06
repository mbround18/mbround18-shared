---

description: "Task list for 006-auth: authentication & authorization crates"
---

# Tasks: Authentication & Authorization Crates

**Input**: Design documents from `/specs/006-auth/`

**Prerequisites**: plan.md (required), spec.md (required for user stories), research.md, data-model.md, contracts/

**Tests**: The spec and constitution (principle IX) require TDD with conformance suites; test tasks are included and MUST be written before the code they exercise.

**Organization**: Tasks are grouped by user story. Story order: US1, US2, US8, US7 are P1; US3, US4, US5 are P2; US6 is P3. US7 (fathom keel migration) is scheduled last among the P1 stories because it exercises every crate; the MVP is US1 + US2 + US8 on the memory store.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (e.g., US1, US2, US3)
- Include exact file paths in descriptions

## Path Conventions

- Library crates: `crates/mbr-auth-*/src/`, tests in `crates/mbr-auth-*/tests/`
- Example binary: `apps/example-service/`
- Guides: `docs/guides/`

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Workspace members, dependency pins, crate skeletons

- [x] T001 Add the twelve crates to `[workspace.members]` and pin `[workspace.dependencies]` in `Cargo.toml`: openidconnect 4, oauth2 5, jsonwebtoken 10 (`rust_crypto`, no default features), webauthn-rs 0.5 (`danger-allow-state-serialisation`), webauthn-rs-proto 0.5, webauthn-authenticator-rs 0.5 (`softpasskey`), subtle 2, sha2 0.10, hmac 0.12, rand 0.9, secrecy 0.10, base64 0.22, uuid 1, url 2, tower-sessions 0.14, sqlx 0.9 (fall back to 0.8 if 0.9 is not on crates.io; record which in `research.md` R21), reqwest 0.12 (`rustls-tls`, `json`, no default features), wiremock 0.6, testcontainers 0.23 + testcontainers-modules
- [x] T002 [P] Create `crates/mbr-auth-core/{Cargo.toml,src/lib.rs,README.md}` with `#![forbid(unsafe_code)]`, workspace lints, feature `mem` (default), deps: secrecy, subtle, sha2, rand, base64, serde, serde_json, url, time, thiserror, tracing, mbr-errors, mbr-testkit (Clock/RandomSource traits only)
- [x] T003 [P] Create `crates/mbr-auth-jwt/{Cargo.toml,src/lib.rs,README.md}` (feature `reqwest` default; deps jsonwebtoken, mbr-auth-core, mbr-health)
- [x] T004 [P] Create `crates/mbr-auth-oidc/{Cargo.toml,src/lib.rs,README.md}` (feature `origin-locked` default; deps openidconnect, reqwest, mbr-auth-core, mbr-auth-jwt, mbr-config)
- [x] T005 [P] Create `crates/mbr-auth-oauth/{Cargo.toml,src/lib.rs,README.md}` (features `github`, `discord` default; deps oauth2, reqwest, mbr-auth-core, mbr-config)
- [x] T006 [P] Create `crates/mbr-auth-store-postgres/{Cargo.toml,src/lib.rs,README.md,migrations/}` and `crates/mbr-auth-store-sqlite/{Cargo.toml,src/lib.rs,README.md,migrations/}` (sqlx with the respective driver, `migrate`, `time`, `json`; feature `integration` on postgres; deps mbr-auth-core, mbr-config, mbr-health)
- [x] T007 [P] Create `crates/mbr-auth-axum/{Cargo.toml,src/lib.rs,README.md}` (features `oidc` default, `oauth-github`, `oauth-discord`, `passkeys`, `postgres`, `sqlite`, `tower-sessions`; deps axum 0.8, tower, http, mbr-auth-core, mbr-errors, optional sibling adapters)
- [x] T008 [P] Create `crates/mbr-auth-passkeys/{Cargo.toml,src/lib.rs,README.md}` (deps webauthn-rs, webauthn-rs-proto, mbr-auth-core, mbr-config)
- [x] T009 [P] Create `crates/mbr-auth-webhooks/`, `crates/mbr-github-app/`, `crates/mbr-k8s-auth/` skeletons (`Cargo.toml`, `src/lib.rs`, `README.md`) with deps per plan.md
- [x] T010 [P] Create `crates/mbr-auth-testkit/{Cargo.toml,src/lib.rs,README.md}` (features `wiremock`, `passkeys`, `http`; deps mbr-auth-core, mbr-auth-jwt, mbr-testkit, mbr-testkit-http, jsonwebtoken, rsa/p256 for key loading, wiremock, webauthn-authenticator-rs) and generate committed fixtures `crates/mbr-auth-testkit/test_keys/{rsa_2048.pem,rsa_2048_alt.pem,ec_p256.pem,github_app.pem}` with a "test only" header comment
- [x] T011 Verify `cargo check --workspace` and `make lint` pass on the empty skeletons; add the `integration` cargo feature matrix entry to the CI workflow (`.github/workflows/ci.yml` or Forgejo equivalent from 001) so `cargo test -p mbr-auth-store-postgres --features integration` runs in a job with Docker

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Core ports, pure logic, memory stores, testkit scaffolding that every story depends on. TDD: unit tests land first within each task.

**⚠️ CRITICAL**: No user story work can begin until this phase is complete

- [x] T012 [P] Implement `crates/mbr-auth-core/src/ct.rs` (`ct_eq` via subtle, length-safe) and `crates/mbr-auth-core/src/token.rs` (`random_token(rng)`, `TokenHash::of`, `TokenHash::csrf_token`, `Display` hex, `FromStr` 64-hex) with tests pinning the fathom-compatible SHA-256 hex output and the CSRF derivation `hex(SHA-256("mbr-auth-csrf-v1" || token_hash))`
- [x] T013 [P] Implement `crates/mbr-auth-core/src/pkce.rs` (`Verifier::new(rng)` 32 bytes base64url, `Challenge` S256) with `crates/mbr-auth-core/tests/pkce_vector.rs` asserting the RFC 7636 Appendix B vector (`dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk` → `E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM`)
- [x] T014 [P] Implement `crates/mbr-auth-core/src/identity.rs` (`UserId` `"<issuer>#<subject>"`, `Role`, `Identity`, `VerifiedIdentity` with redacted `Debug`, `PendingLogin::new(rng, clock, return_to)`) and `crates/mbr-auth-core/src/provider.rs` (`IdentityProvider` trait, `RefreshError`, `DynIdentityProvider`, `SharedProvider`) per data-model.md §1.1–1.2
- [x] T015 [P] Implement `crates/mbr-auth-core/src/claims.rs` (`RoleMapping`, `ClaimsConfig::{generic,keycloak,keycloak_client}`, dotted-path `lookup`, `map_identity`) with `crates/mbr-auth-core/tests/claims_mapping.rs` covering `realm_access.roles`, `resource_access.<client>.roles`, string-vs-array role claims, `required` unmet → `NotAMember`
- [x] T016 [P] Implement `crates/mbr-auth-core/src/csrf.rs` (`RequestParts`, `CsrfConfig::from_public_origin`, `CsrfError`, `check_mutation`, `safe_return_path`) with `crates/mbr-auth-core/tests/csrf_table.rs` encoding every row of contracts/csrf.md's decision table and the `safe_return_path` pins
- [x] T017 [P] Implement `crates/mbr-auth-core/src/error.rs` (`AuthError`, `StoreError`, `#[non_exhaustive]`, `code()`, `status()` as `u16`) exactly per data-model.md §1.10
- [x] T018 Implement `crates/mbr-auth-core/src/session/{mod.rs,store.rs,policy.rs}` (`Session`, `SessionScope`, `SessionPolicy` + builder with defaults 8h/30m/10/5m/60s/15m, `SessionStore` trait, `UserDirectory` trait in `mod.rs`) per data-model.md §1.5–1.6 (depends on T014, T017)
- [x] T019 Implement `crates/mbr-auth-core/src/challenge.rs` (`ChallengeKind`, `Challenge`, `ChallengeStore`), `crates/mbr-auth-core/src/passkeys/mod.rs` (`CredentialId`, `PasskeyCredential`, `PasskeyStore`), `crates/mbr-auth-core/src/recovery.rs` (`RecoveryCode`, `RecoveryCodes::{COUNT,generate,normalise,hash}`, `RecoveryCodeStore`) with unit tests for Crockford normalisation (`O→0`, `I/L→1`, case, hyphens) and the 80-bit code format (depends on T014, T017)
- [x] T020 Implement `crates/mbr-auth-core/src/session/manager.rs` (`SessionManager::{new,issue,resolve,end,end_all,rotate,bump_authz_epoch,sweep_once,sweeper,subscribe}`, `EndReason`, `SessionEvent`, per-user cap eviction oldest-first, touch coalescing at `touch_granularity`, epoch check on resolve) with `crates/mbr-auth-core/tests/session_manager.rs` using `FakeClock`/`FakeRandom` and `MemoryAuthStore` (depends on T018)
- [x] T021 Implement `crates/mbr-auth-core/src/session/mem.rs` and `crates/mbr-auth-core/src/passkeys/mem.rs` → `MemoryAuthStore` implementing `SessionStore + UserDirectory + ChallengeStore + PasskeyStore + RecoveryCodeStore` behind feature `mem` (depends on T018, T019)
- [x] T022 [P] Implement `crates/mbr-auth-testkit/src/keys.rs` (load the PEM fixtures into `SecretBox<Vec<u8>>` + JWK), `crates/mbr-auth-testkit/src/claims.rs` (`ClaimsBuilder`) and `crates/mbr-auth-testkit/src/jar.rs` (`SessionJar` over `mbr-testkit-http::oneshot`, feature `http`)
- [x] T023 Implement `crates/mbr-auth-testkit/src/fake_provider.rs` (`FakeProvider::{new,stage_code,stage_error,stage_refresh_error,rotate_keys,jwks,id_token,access_token,forge,fetch_count,with_end_session}`, `Forgery` enum, `StagedError`; implements `IdentityProvider` and `JwksFetch`) per contracts/testkit.md (depends on T014, T022)
- [x] T024 Write `crates/mbr-auth-testkit/src/conformance/session_store.rs` → `session_store_conformance!` macro generating every S/U/C/H test in contracts/session-store.md (depends on T018, T019)
- [x] T025 [P] Write `crates/mbr-auth-testkit/src/conformance/passkey_store.rs` → `passkey_store_conformance!` generating every P/R test in contracts/session-store.md (depends on T019)
- [x] T026 [P] Write `crates/mbr-auth-testkit/src/conformance/provider.rs` → `provider_conformance!` generating rows 1–12 of contracts/identity-provider.md (depends on T023)
- [x] T027 Invoke all three macros against the memory store / `FakeProvider` in `crates/mbr-auth-core/tests/conformance.rs` and `crates/mbr-auth-testkit/tests/self_test.rs`; fix `MemoryAuthStore` until green (depends on T021, T024–T026)

**Checkpoint**: Core ports, memory store and testkit are green; adapters can be built in parallel

---

## Phase 3: User Story 1 - Service author adds browser login with one provider and one store (Priority: P1) 🎯 MVP

**Goal**: OIDC provider adapter + axum cookies/extractors/layers/routes so `/auth/login → callback → /auth/me → logout` works on the memory store with `__Host-` cookies and CSRF.

**Independent Test**: `crates/mbr-auth-axum/tests/login_flow.rs` drives a `SessionJar` through `FakeProvider`/wiremock issuer: login sets both cookies, `/api/me` returns the identity, cross-site POST is 403, logout clears cookies and redirects to the IdP end-session URL.

### Tests for User Story 1

- [x] T028 [P] [US1] Write `crates/mbr-auth-oidc/tests/conformance.rs` invoking `provider_conformance!` against `OidcProvider::discover` pointed at `wiremock_issuer::start(fake)` (fails until T033)
- [x] T029 [P] [US1] Write `crates/mbr-auth-axum/tests/cookies.rs` (attribute strings for https origin, `http://localhost:3000`, rejection of `http://example.com`; `cookie_value` across multiple `Cookie` headers; clear variants) and `crates/mbr-auth-axum/tests/extractors.rs` (`SessionUser` 401 body with `loginUrl`, `insufficient_scope`, `OptionalUser`, `ManagementUser`)
- [x] T030 [P] [US1] Write `crates/mbr-auth-axum/tests/csrf_layer.rs` (safe methods pass; mutation without session 401; with session but bad `Origin` 403 `csrf_rejected`; valid `x-csrf-token` 200; `SessionUser` extension inserted) and `crates/mbr-auth-axum/tests/login_flow.rs` (full browser journey, `return_to` sanitised, bad `state` 400, IdP `error=` 400 `login_denied`, `end_session` Some/None branches)

### Implementation for User Story 1

- [x] T031 [US1] Implement `crates/mbr-auth-testkit/src/wiremock_issuer.rs` (`start(fake) -> MockIssuer` serving discovery, jwks with failure toggle, authorize, token with `code_verifier` validation, userinfo, logout; `fetch_count`, `last_token_request`) behind feature `wiremock` (depends on T023)
- [x] T032 [P] [US1] Implement `crates/mbr-auth-oidc/src/config.rs` (`OidcConfig` builder + `from_env(lookup, prefix)` reading `<P>_ISSUER`, `<P>_CLIENT_ID`, `<P>_CLIENT_SECRET(_FILE|_BASE64)`, `<P>_REDIRECT_URL`, `<P>_SCOPES`, `<P>_CA_FILE`, `<P>_CLAIMS_PRESET`, `<P>_ROLES_CLAIM`, `<P>_ROLE_OWNER|ADMIN|USER|REQUIRED`, `<P>_SILENT_REAUTH`; https-unless-loopback validation) and `crates/mbr-auth-oidc/src/origin_locked.rs` (`OriginLockedClient`: host lock, 10 s, 1 MiB, no redirects, optional CA file) with `crates/mbr-auth-oidc/tests/origin_locked.rs`
- [x] T033 [US1] Implement `crates/mbr-auth-oidc/src/{discovery.rs,provider.rs,error.rs}`: `OidcProvider::discover`, `IdentityProvider` impl (PKCE S256, nonce ct check, `map_identity`, refresh transient/rejected, `end_session` with `id_token_hint`), `OidcError` → `AuthError`; `tracing` span `auth.exchange` (depends on T031, T032; makes T028 green)
- [x] T034 [P] [US1] Implement `crates/mbr-auth-axum/src/cookie.rs` (`CookieConfig::from_public_origin`, `session_cookie_name`, `csrf_cookie_name`, `same_site`, `set_session`, `set_csrf`, `clear_session`, `clear_csrf`, `cookie_value`; `__Host-` + Secure rules; `set_sensitive`) (makes cookies.rs green)
- [x] T035 [US1] Implement `crates/mbr-auth-axum/src/state.rs` (`AuthState` + builder: `provider`, `store`, `policy`, `claims`, `cookies`, `csrf`, `routes(RoutePaths)`, `finish()` validating config and starting the sweeper via `SessionManager::sweeper`) and `crates/mbr-auth-axum/src/error.rs` (`From<AuthError> for ApiError`, status/code table from contracts/http-routes.md, `Cache-Control: no-store`) (depends on T020, T034)
- [x] T036 [US1] Implement `crates/mbr-auth-axum/src/extract.rs` (`SessionUser`, `ManagementUser`, `OptionalUser`; reuse request extension; 401 body with `loginUrl`) and `crates/mbr-auth-axum/src/layers/{mod.rs,csrf.rs,principal.rs}` (`CsrfLayer`, `PrincipalLayer`/`CurrentPrincipal`/`Principal`) (depends on T035; makes extractors.rs and csrf_layer.rs green)
- [x] T037 [US1] Implement `crates/mbr-auth-axum/src/routes/{mod.rs,login.rs,callback.rs,logout.rs,me.rs}` per contracts/http-routes.md (challenge-store-backed `PendingLogin`, `safe_return_path`, `users.upsert`, `sessions.issue`, cookie set/clear, end-session redirect, `/auth/me` JSON with `csrfToken`, `expose_claims` default false) (depends on T036; makes login_flow.rs green)
- [x] T038 [US1] Wire `apps/example-service/src/auth.rs` (builder from env, `/api/me` behind `SessionUser`, `routes` nested at `/auth`, `CsrfLayer` inside 005 `Hardening`) and `apps/example-service/tests/auth.rs` (SessionJar journey with `FakeProvider`); confirm `/auth` is in the StaticSite `api_prefixes` from 005 (depends on T037)

**Checkpoint**: Browser login works end to end on the memory store; this is the MVP skeleton

---

## Phase 4: User Story 2 - Verified identity is independent of the provider (Priority: P1)

**Goal**: GitHub and Discord adapters pass the same provider conformance suite as OIDC; application code sees only `Identity`; `UserId` is stable; `authz_epoch` ends sessions on role changes.

**Independent Test**: `crates/mbr-auth-oauth/tests/conformance_{github,discord}.rs` green; `crates/mbr-auth-axum/tests/login_flow.rs` parametrised over the three providers yields identical `/auth/me` shapes (minus `provider`); `bump_authz_epoch` → next request 401.

### Tests for User Story 2

- [x] T039 [P] [US2] Write `crates/mbr-auth-oauth/tests/conformance_github.rs` and `conformance_discord.rs` invoking `provider_conformance!` against `wiremock_issuer::start_oauth(fake, Flavor::GitHub|Discord)` (fails until T042/T043)
- [x] T040 [P] [US2] Write `crates/mbr-auth-oauth/tests/gating.rs` (GitHub `allowed_orgs` unmet → `NotAMember`; Discord guild/role gating per research R17; refresh → `Rejected` for GitHub) and extend `crates/mbr-auth-core/tests/session_manager.rs` with the epoch-bump-ends-sessions case

### Implementation for User Story 2

- [x] T041 [US2] Extend `crates/mbr-auth-testkit/src/wiremock_issuer.rs` with `start_oauth(fake, Flavor)` serving GitHub (`/login/oauth/access_token`, `/user`, `/user/emails`, `/user/orgs`) and Discord (`/api/oauth2/token`, `/api/v10/users/@me`, `/api/v10/users/@me/guilds`, guild member) endpoints from staged claims (depends on T031)
- [x] T042 [P] [US2] Implement `crates/mbr-auth-oauth/src/{config.rs,github.rs,error.rs}` (`GitHubConfig` builder + `from_env(lookup, "GITHUB")`, `GitHub: IdentityProvider`, issuer `https://github.com`, verified primary email, org gating, `OAuthError`) (depends on T041)
- [x] T043 [P] [US2] Implement `crates/mbr-auth-oauth/src/discord.rs` (`DiscordConfig`, `Discord: IdentityProvider`, issuer `https://discord.com`, guild gating, roles from guild member roles via `RoleMapping`) (depends on T041)
- [x] T044 [US2] Add `oauth-github` / `oauth-discord` features to `crates/mbr-auth-axum/Cargo.toml`, `AuthState::builder().provider(..)` accepts any `IdentityProvider`, and parametrise `crates/mbr-auth-axum/tests/login_flow.rs` over OIDC/GitHub/Discord asserting identical `/auth/me` JSON shape and stable `userId` across two logins (depends on T037, T042, T043)
- [x] T045 [US2] Expose `AuthState::bump_authz_epoch(user_id)` and `SessionManager::subscribe` in `crates/mbr-auth-axum/src/state.rs`; test in `crates/mbr-auth-axum/tests/extractors.rs` that a bumped epoch makes the next `SessionUser` extraction 401 and clears cookies (depends on T036)

**Checkpoint**: Three providers interchangeable behind one trait

---

## Phase 5: User Story 8 - End user signs in with a passkey (Priority: P1)

**Goal**: `mbr-auth-passkeys` ceremonies with UV required, counter/clone detection, recovery codes; axum routes; `SoftAuthenticator` fixture; memory store passes `passkey_store_conformance!`.

**Independent Test**: `crates/mbr-auth-axum/tests/passkey_flow.rs`: login via OIDC, register a passkey (receives 10 recovery codes), log out, sign in with the passkey only, counter rollback → 403 `credential_cloned`, recovery code → 15 min `credential_management` session, delete last passkey → 409 unless provider present.

### Tests for User Story 8

- [x] T046 [P] [US8] Implement `crates/mbr-auth-testkit/src/soft_authenticator.rs` (`SoftAuthenticator::{new,register,authenticate,set_counter,clone_authenticator}`, `SoftAuthenticatorOptions { user_verification, counter, rng }`) over `webauthn-authenticator-rs` SoftPasskey behind feature `passkeys`, with a self-test in `crates/mbr-auth-testkit/tests/self_test.rs` (depends on T022)
- [x] T047 [P] [US8] Write `crates/mbr-auth-passkeys/tests/ceremonies.rs` (register → login happy path; UV absent → `UserVerificationRequired`; `danger_user_verification_preferred` accepts it; wrong challenge kind → `InvalidState`; other user's challenge → `InvalidState`; counter rollback → `CredentialCloned` + flagged; cloned credential login → `InvalidCredential`; first credential returns 10 codes, second returns none; recovery consume once; `LastCredential` rule) and `crates/mbr-auth-passkeys/tests/config_validation.rs` (rp_id/origin rules, TTL bounds, loopback http) (fails until T049)
- [x] T048 [P] [US8] Write `crates/mbr-auth-axum/tests/passkey_flow.rs` per the Independent Test above using `SessionJar` + `SoftAuthenticator` (fails until T050)

### Implementation for User Story 8

- [x] T049 [US8] Implement `crates/mbr-auth-passkeys/src/{config.rs,ceremonies.rs,error.rs}` (`PasskeyConfig` builder/`from_env`/`validate`, `Ceremonies` with `register_start/finish`, `login_start/finish`, `list`, `delete`, `rename`, `regenerate_recovery_codes`, `consume_recovery_code`; `RegistrationOutcome`; webauthn-rs state serialised into `Challenge.payload`; counter rule; constant-time dummy path for malformed recovery codes; `tracing` events) per contracts/passkeys.md (depends on T019, T021, T046; makes T047 green)
- [x] T050 [US8] Implement `crates/mbr-auth-axum/src/routes/{passkeys.rs,recovery.rs}` behind feature `passkeys` (all nine routes in contracts/http-routes.md, `PasskeySummary` JSON, `challengeId` + `publicKey` envelope, CSRF on mutations, `Max-Age=900` cookies for recovery sessions, `has_other_login` from `provider.is_some()`) and `AuthState::builder().passkeys(PasskeyConfig)` (depends on T037, T049; makes T048 green)
- [x] T051 [US8] Allow passkey-only deployments: `AuthState::builder()` without `.provider(..)` → `/auth/login` returns 503 `provider_unavailable`, `SessionUser` 401 body `loginUrl` points at `/auth/passkeys/login/start`; test in `crates/mbr-auth-axum/tests/passkey_flow.rs` (depends on T050)
- [x] T052 [US8] Add passkey registration/login to `apps/example-service/src/auth.rs` and a `SoftAuthenticator`-driven case to `apps/example-service/tests/auth.rs`; note the `RateLimitLayer` placement on `/auth/passkeys/login/start` and `/auth/recovery` (depends on T050)

**Checkpoint**: MVP complete — core + oidc + axum + memory store + passkeys

---

## Phase 6: User Story 4 - Operator ends sessions and bounds their lifetime (Priority: P2)

**Goal**: Persistent stores (Postgres, SQLite) passing both store conformance suites; sweeper; per-user caps; `end_all`; health checks; tower-sessions bridge.

**Independent Test**: `cargo test -p mbr-auth-store-sqlite` and `cargo test -p mbr-auth-store-postgres --features integration` green on both conformance macros; restarting the example with Postgres keeps sessions; `end_all(user)` → all that user's cookies 401 on next request.

### Tests for User Story 4

- [x] T053 [P] [US4] Write `crates/mbr-auth-store-sqlite/tests/conformance.rs` (`session_store_conformance!` ×2 for `connect_memory`/`connect_temp_file`, `passkey_store_conformance!`) (fails until T057)
- [x] T054 [P] [US4] Write `crates/mbr-auth-store-postgres/tests/conformance.rs` (`#[cfg(feature = "integration")]` both macros over `testing::container()`) and `crates/mbr-auth-store-postgres/src/testing.rs` (testcontainers Postgres 17, process-cached) (fails until T056)
- [x] T055 [P] [US4] Write `crates/mbr-auth-axum/tests/tower_sessions.rs` (`SessionStoreAdapter` satisfies tower-sessions 0.14 `SessionStore` contract: save/load/delete, expiry honoured) (fails until T059)

### Implementation for User Story 4

- [x] T056 [US4] Write `crates/mbr-auth-store-postgres/migrations/0001_auth_sessions.sql` and `0002_auth_passkeys.sql` (data-model.md §11, `auth_users`, `auth_user_epochs`, `auth_sessions`, `auth_challenges`, `auth_passkeys`, `auth_recovery_codes`, indexes, cascades) and implement `crates/mbr-auth-store-postgres/src/{lib.rs,session.rs,users.rs,challenge.rs,passkeys.rs,recovery.rs,health.rs,error.rs}` (`PgAuthStore::connect(&DatabaseConfig)`, `skip_migrations`, `migrate`, epoch read `FOR UPDATE` inside insert txn, `DELETE … RETURNING` take, conditional `UPDATE` consume, `HealthCheck` name `auth-store-postgres`, sqlx error mapping, spans `auth.store.<op>`) (depends on T024, T025; makes T054 green)
- [x] T057 [US4] Write `crates/mbr-auth-store-sqlite/migrations/0001_auth_sessions.sql`, `0002_auth_passkeys.sql` (type substitutions per data-model.md §11.4) and implement `crates/mbr-auth-store-sqlite/src/*` mirroring T056 (`SqliteAuthStore::{connect,connect_memory,connect_temp_file}`, WAL + `busy_timeout`, `BEGIN IMMEDIATE` for insert, `HealthCheck` name `auth-store-sqlite`) (depends on T024, T025; makes T053 green)
- [x] T058 [US4] Add `postgres`/`sqlite` features to `crates/mbr-auth-axum/Cargo.toml` with `AuthState::builder().store(Arc<PgAuthStore|SqliteAuthStore>)` convenience re-exports; register the store's `HealthCheck` in `apps/example-service/src/auth.rs` with the 005 health router; `DATABASE_URL`-driven selection in the example (depends on T056, T057)
- [x] T059 [US4] Implement `crates/mbr-auth-axum/src/tower_sessions.rs` (`SessionStoreAdapter<S: SessionStore>` implementing tower-sessions 0.14 `SessionStore`, record stored as `Challenge`-like opaque JSON in `auth_sessions.identity` with `provider = "tower-sessions"`; documented as a migration shim for nats-map) behind feature `tower-sessions` (depends on T021; makes T055 green)
- [x] T060 [US4] Sweeper and lifecycle: `AuthState::finish` spawns `SessionManager::sweeper(interval)` (both sessions and challenges), exposes `AuthState::shutdown()`; add `SessionEvent` broadcast test (`Ended{reason: Logout|Expired|Evicted|Revoked|EpochBump}`) in `crates/mbr-auth-core/tests/session_manager.rs`; document operator procedure for `end_all`/`bump_authz_epoch` in `crates/mbr-auth-axum/README.md` (depends on T020, T035)

**Checkpoint**: Sessions persist across restarts on either database; operators can end them

---

## Phase 7: User Story 3 - API author protects a resource server with bearer tokens (Priority: P2)

**Goal**: `mbr-auth-jwt` with alg allowlist, JWKS cache (soft age 15 m, fruitless 60 s, retain on failure), `IdTokenVerifier`, `AccessTokenVerifier`, `WWW-Authenticate` challenge; `Credential`/`ApiKeyResolver`/`BearerLayer` in axum; OIDC adapter uses the same verifier semantics.

**Independent Test**: `crates/mbr-auth-jwt/tests/forgeries.rs` rejects every row of the forgery table offline in < 5 s; `jwks_cache.rs` asserts fetch counts for US3 AS1–AS4; `crates/mbr-auth-axum/tests/bearer.rs` returns 401/403 with the right `WWW-Authenticate`.

### Tests for User Story 3

- [x] T061 [P] [US3] Write `crates/mbr-auth-jwt/tests/jwks_cache.rs` (five pinned cases in contracts/verifiers.md using `FakeProvider` as `JwksFetch` + `FakeClock`) (fails until T064)
- [x] T062 [P] [US3] Write `crates/mbr-auth-jwt/tests/forgeries.rs` (every `Forgery` × both verifiers → expected reason; leeway acceptance; multi-aud needs `azp`) and `crates/mbr-auth-jwt/tests/access_token.rs` (`scope`/`scp` string-and-array union, `required_scopes` → `Forbidden`, `challenge()` strings for Missing/Invalid/Forbidden) (fails until T065)
- [x] T063 [P] [US3] Write `crates/mbr-auth-axum/tests/bearer.rs` (`BearerLayer` 401 + `WWW-Authenticate` with `resource_metadata`, 403 `insufficient_scope`, 502 when JWKS down; `Credential` extractor: Bearer wins over cookie, `ApiKeyResolver` fake) (fails until T066)

### Implementation for User Story 3

- [x] T064 [US3] Implement `crates/mbr-auth-jwt/src/{algs.rs,jwks.rs,error.rs,health.rs}` (`ALLOWED_ALGS`, kty/crv compatibility check, `JwksFetch` trait + `ReqwestFetch` (feature `reqwest`, 10 s, 1 MiB), `JwksCacheConfig`, `JwksCache::{new,key_for,refresh,stats}` with single in-flight fetch, `JwtError`, `HealthCheck` `auth-jwks` reporting last fetch age) (depends on T023; makes T061 green)
- [x] T065 [US3] Implement `crates/mbr-auth-jwt/src/{id_token.rs,access_token.rs,sign.rs}` (`IdTokenVerifier`/`IdTokenConfig` with leeway clamp ≤ 300 s, `AccessTokenVerifier`/`AccessTokenConfig`/`AccessClaims`/`challenge()`, `sign::rs256` for `SecretBox` PEM) per contracts/verifiers.md (depends on T064; makes T062 green)
- [x] T066 [US3] Implement `crates/mbr-auth-axum/src/bearer.rs` (`BearerLayer<F>` over `AccessTokenVerifier`, `Credential`, `ApiKeyResolver` trait, `Principal::{Session,ApiKey,Bearer}` integration with `PrincipalLayer`, 401/403/502 mapping, `WWW-Authenticate`) (depends on T036, T065; makes T063 green)
- [x] T067 [US3] Implement `crates/mbr-auth-oidc/src/manual.rs` (`OidcConfig::manual_endpoints(authorize, token, jwks, end_session)` for issuers without discovery; ID tokens verified through `mbr-auth-jwt::IdTokenVerifier` with the shared `JwksCache`) and parity test in `crates/mbr-auth-oidc/tests/discovery.rs` that discovery and manual modes reject the full forgery table identically (depends on T033, T065)
- [x] T068 [US3] Add a bearer-protected `/api/admin` route to `apps/example-service/src/auth.rs` using `BearerLayer` with `required_scopes = ["admin"]`; test in `apps/example-service/tests/auth.rs` (depends on T066)

**Checkpoint**: Resource servers and browser login share one verifier and one JWKS cache

---

## Phase 8: User Story 5 - Service author verifies webhooks and mints GitHub App tokens (Priority: P2)

**Goal**: `mbr-auth-webhooks` (GitHub `x-hub-signature-256`, Forgejo/Gitea, generic `x-mbr-signature`, previous-secret rotation window, delivery dedupe) and `mbr-github-app` (RS256 App JWT iat−60/exp+540, installation token cache with early refresh).

**Independent Test**: `crates/mbr-auth-webhooks/tests/vectors.rs` passes GitHub's published HMAC example and rejects a one-byte change; rotation accepts old secret inside the window only; `crates/mbr-github-app/tests/installation_cache.rs` mints once per installation per ~55 min with `FakeClock`.

### Tests for User Story 5

- [x] T069 [P] [US5] Write `crates/mbr-auth-webhooks/tests/{vectors.rs,rotation.rs,dedupe.rs}` (GitHub docs vector `sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17` for secret `It's a Secret to Everybody` / body `Hello, World!`; prefix handling; constant-time mismatch; missing header; rotation window `previous_valid_until`; `MemoryDedupe` LRU 10k / 24 h with `FakeClock`) (fails until T071)
- [ ] T070 [P] [US5] Write `crates/mbr-github-app/tests/{jwt.rs,installation_cache.rs}` (JWT header `alg=RS256`, claims `iss=app_id`, `iat=now-60`, `exp=now+540`, verifiable with the fixture public key; cache mints via wiremock `POST /app/installations/{id}/access_tokens` once, refreshes 5 min before `expires_at`, concurrent callers share one mint, 401 from GitHub → `Upstream`) (fails until T072)

### Implementation for User Story 5

- [x] T071 [US5] Implement `crates/mbr-auth-webhooks/src/{scheme.rs,secrets.rs,verify.rs,dedupe.rs,error.rs}` (`Scheme::{GitHub,Forgejo,Generic{header}}`, `Secrets { current: SecretString, previous: Option<(SecretString, OffsetDateTime)> }`, `verify(scheme, headers, body, secrets, now)`, `delivery_id(scheme, headers)`, `DeliveryDedupe` trait + `MemoryDedupe`, `WebhookError` `#[non_exhaustive]`) (depends on T012; makes T069 green)
- [ ] T072 [US5] Implement `crates/mbr-github-app/src/{config.rs,jwt.rs,installation.rs,error.rs}` (`GitHubAppConfig::from_env` reading `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY(_FILE|_BASE64)`, `GITHUB_API_URL`; `AppJwt::mint(clock)` via `mbr_auth_jwt::sign::rs256`; `InstallationTokens::{new,token_for(installation_id),invalidate}` with `SecretString` tokens and early refresh; `OriginLockedClient` reuse) (depends on T065; makes T070 green)
- [ ] T073 [US5] Add `crates/mbr-auth-axum/src/layers/webhook.rs` (`WebhookVerifyLayer` buffering body up to 1 MiB, rejecting 401 `invalid_signature` / 409 `duplicate_delivery`, exposing `VerifiedWebhook { scheme, delivery_id, body }` extension) behind feature `webhooks`, with test `crates/mbr-auth-axum/tests/webhooks.rs` (depends on T071)

**Checkpoint**: keel's `hooks.rs` and gh-audit's `gh-core` have drop-in replacements

---

## Phase 9: User Story 6 - Operator-side process authenticates to Kubernetes as a user (Priority: P3)

**Goal**: `mbr-k8s-auth`: `TokenCell` re-reading the SA token, `ImpersonationLayer` adding `Impersonate-User`/`Impersonate-Group` (fail closed, sensitive headers), `get_secret_key` for file-mounted keys.

**Independent Test**: `crates/mbr-k8s-auth/tests/token_cell.rs` re-reads the file after mtime change and never logs the value; `impersonate.rs` verifies headers are set from `CurrentPrincipal` and the request is rejected (not forwarded) when no principal is present.

### Tests for User Story 6

- [ ] T074 [P] [US6] Write `crates/mbr-k8s-auth/tests/token_cell.rs` (temp file; `FakeClock`-driven re-read interval; redacted `Debug`; missing file → `K8sAuthError::Unavailable`) and `crates/mbr-k8s-auth/tests/impersonate.rs` (tower `Service` wrapper; headers from `ImpersonationConfig::from_identity`; group prefix; no principal → `Forbidden` without upstream call; headers `set_sensitive`) (fails until T075)

### Implementation for User Story 6

- [ ] T075 [US6] Implement `crates/mbr-k8s-auth/src/{token_cell.rs,sa_token.rs,impersonate.rs,secret_key.rs,error.rs}` (`TokenCell::{from_path,get}`, `ServiceAccountToken::default_path()`, `ImpersonationConfig { user_from: UserId|Email|Subject, group_prefix, extra_groups }`, `ImpersonationLayer`, `get_secret_key(lookup, name) -> SecretBox<[u8; 32]>` honouring `NAME_FILE` mode 0400 check, `K8sAuthError`) (depends on T014; makes T074 green)
- [ ] T076 [US6] Document kube-rs integration (wrapping `kube::Client`'s `Service`) in `crates/mbr-k8s-auth/README.md` with a compile-tested doc example behind feature `kube-example` (depends on T075)

**Checkpoint**: fathom's `kubeauth.rs` and slam's `libs/kube` can be replaced

---

## Phase 10: User Story 7 - Maintainer migrates fathom keel to the shared crates with no behaviour change (Priority: P1)

**Goal**: Row-level compatibility with fathom keel's session table, keycloak claims preset, identical cookie/CSRF semantics, and a written per-repo migration guide.

**Independent Test**: `crates/mbr-auth-store-postgres/tests/keel_compat.rs` loads a fixture dump of keel's `sessions` rows, runs `migrations/compat/fathom_keel_to_mbr.sql`, and existing session cookies (tokens from the fixture) resolve through `PgAuthStore`; `/auth/me` for a keycloak `realm_access.roles` token yields keel's `InstanceRole` mapping.

### Tests for User Story 7

- [ ] T077 [P] [US7] Write `crates/mbr-auth-store-postgres/tests/keel_compat.rs` (`#[cfg(feature = "integration")]`; fixture `tests/fixtures/keel_sessions.sql` with representative rows: token hash hex, identity JSON, authz_epoch; after compat migration every row resolves, `csrfToken` derivation is stable, epoch honoured) (fails until T079)
- [ ] T078 [P] [US7] Write `crates/mbr-auth-core/tests/claims_mapping.rs` additions: `ClaimsConfig::keycloak()` reproduces keel's `RoleMapping{claim: "realm_access.roles", owner, admin, user, required}` behaviour for owner/admin/user/none tokens; `keycloak_client("keel")` reads `resource_access.keel.roles`

### Implementation for User Story 7

- [ ] T079 [US7] Write `crates/mbr-auth-store-postgres/migrations/compat/fathom_keel_to_mbr.sql` (rename/copy keel `sessions` → `auth_sessions`, backfill `auth_users`/`auth_user_epochs` from distinct `user_id`/`authz_epoch`, default `scope = 'full'`, `idle_expires_at = last_seen + 30m`; idempotent; column names to be confirmed against the keel schema at implementation — flagged assumption) and `PgAuthStore::connect(..).with_compat_migration()` opt-in (depends on T056; makes T077 green)
- [ ] T080 [US7] Cookie-name compatibility: `CookieConfig::session_cookie_name("fathom_session")` yields `__Host-fathom_session` and `__Host-fathom_session-csrf`; test in `crates/mbr-auth-axum/tests/cookies.rs`; confirm `check_mutation` matches fathom `csrf.rs` semantics row-for-row (depends on T034)
- [ ] T081 [US7] Write `docs/guides/auth-migration.md`: per-repo checklists for fathom keel/depths (compat migration, cookie name, `ClaimsConfig::keycloak()`, env rename table `FATHOM_OIDC_*` → `OIDC_*`), nats-map (`SessionStoreAdapter`, `PrincipalLayer`), slam (`mbr-auth-jwt` + `Credential`), audit-mcp (`BearerLayer`), viki (replace HS256 cookie + UUID PKCE; gaps listed in research doc), gh-audit (`mbr-github-app`, `SecretString`), valheim/bopomofo (`Discord` adapter) (depends on T079, T080)
- [ ] T082 [US7] Verify SC-002 behaviour parity: run the example service with `ClaimsConfig::keycloak()` against the wiremock issuer using fathom's realm fixture claims; record the comparison table in `docs/guides/auth-migration.md` (depends on T081)

**Checkpoint**: All P1 stories complete

---

## Phase 11: Polish & Cross-Cutting Concerns

**Purpose**: Documentation fragments, hygiene, final gates

- [ ] T083 [P] Write `crates/mbr-auth-core/llms.md` (six H2 sections: Purpose, When not to use, Features, Environment, Wiring example, Test adapter)
- [ ] T084 [P] Write `crates/mbr-auth-jwt/llms.md`
- [ ] T085 [P] Write `crates/mbr-auth-oidc/llms.md` (Environment lists every `OIDC_*` variable)
- [ ] T086 [P] Write `crates/mbr-auth-oauth/llms.md` (`GITHUB_*`, `DISCORD_*`)
- [ ] T087 [P] Write `crates/mbr-auth-store-postgres/llms.md` and `crates/mbr-auth-store-sqlite/llms.md` (migrations, `DATABASE_URL`, compat migration opt-in)
- [ ] T088 [P] Write `crates/mbr-auth-axum/llms.md` (features table, routes table, extractor table, 401/403 bodies)
- [ ] T089 [P] Write `crates/mbr-auth-passkeys/llms.md` (`PASSKEY_*`, UV policy, `danger_user_verification_preferred`)
- [ ] T090 [P] Write `crates/mbr-auth-webhooks/llms.md`, `crates/mbr-github-app/llms.md` (`GITHUB_APP_*`), `crates/mbr-k8s-auth/llms.md`
- [ ] T091 [P] Write `crates/mbr-auth-testkit/llms.md` (macro usage from contracts/testkit.md, `FakeProvider`, `SoftAuthenticator`, `SessionJar`)
- [ ] T092 Write `docs/guides/auth.md` adoption guide (choose provider, choose store, cookies/CSRF for SPAs, passkeys and recovery, bearer resource servers, operator runbook for ending sessions, security defaults and every `danger_*` opt-out with its consequence)
- [ ] T093 Run `make llms-check`, `make doc` (deny `rustdoc::broken_intra_doc_links`), `cargo deny`/`cargo audit` from 001 gates; ensure no `openssl`/`aws-lc-rs`/`ring` duplicate crypto stacks appear in `cargo tree -d` beyond what `rustls` needs
- [ ] T094 Security review pass against FR list: grep for `unwrap(`/`expect(` outside `#[cfg(test)]`, `Debug` derives on secret-bearing types, `println!`, any `SameSite=None`, any `HS` alg string; record results in `specs/006-auth/checklists/security.md`
- [ ] T095 Run the full batch-end gate once: `make check` (fmt, lint, test, doc, llms-check) plus `cargo test -p mbr-auth-store-postgres --features integration`; confirm SC-001 (every conformance invocation green, no `#[ignore]` outside `integration`), SC-003 (forgery suite < 5 s), SC-004 (zero JWKS fetches on cached kid) and update `specs/006-auth/spec.md` status line

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: no dependencies; T002–T010 parallel after T001.
- **Foundational (Phase 2)**: depends on Phase 1; blocks all stories. Internal order: T012–T017 parallel → T018, T019 → T020, T021 → T022, T023 → T024–T026 → T027.
- **US1 (Phase 3)**: depends on Phase 2. Tests T028–T030 first; T031 → T033; T032 ∥ T034; T035 → T036 → T037 → T038.
- **US2 (Phase 4)**: depends on US1 (T031, T037). T041 → T042 ∥ T043 → T044; T045 only needs T036.
- **US8 (Phase 5)**: depends on Phase 2 and T037. T046 ∥ T047 ∥ T048 → T049 → T050 → T051, T052.
- **US4 (Phase 6)**: depends on Phase 2 (T024, T025); T058–T060 need US1's `AuthState` (T035). Can start in parallel with US1 for the store crates.
- **US3 (Phase 7)**: depends on T023 (FakeProvider) and T036; T067 needs US1's T033. Store-independent; can run in parallel with US4.
- **US5 (Phase 8)**: T071 needs only T012; T072 needs T065 (US3); T073 needs T036.
- **US6 (Phase 9)**: needs only T014; fully parallel with US3–US5.
- **US7 (Phase 10)**: depends on US1, US2, US3, US4 (all crates it migrates); last of the P1 stories by design.
- **Polish (Phase 11)**: after all stories; T083–T091 parallel; T092 after T081; T093–T095 sequential last.

### User Story Dependencies

| Story | Depends on | Reason |
|---|---|---|
| US1 | Foundational | first adapter + axum glue |
| US2 | US1 | reuses wiremock issuer, routes, login_flow test |
| US8 | Foundational, US1 routes | passkey routes mount next to login routes; recovery session cookies reuse `CookieConfig` |
| US4 | Foundational (+ US1 for wiring) | conformance suites exist before stores |
| US3 | Foundational (+ US1 for manual-mode parity) | verifier is HTTP-free |
| US5 | US3 (`sign::rs256`) | GitHub App JWT signing |
| US6 | Foundational | independent |
| US7 | US1, US2, US3, US4 | migration exercises every crate |

### Parallel Opportunities

- After Phase 2: US1, US4 store crates, US3 jwt crate, US6 can proceed on four tracks simultaneously (different crates, no shared files).
- Within each story, all `[P]` test tasks are written together first, then implementation.
- Polish llms.md tasks T083–T091 are nine independent files.

### Within Each User Story

- Conformance/contract tests before implementation; the task that "makes X green" is named in each implementation task.
- Core trait changes are not allowed inside a story phase; if an adapter needs a port change, add it in a Foundational follow-up task so every other adapter sees it.

---

## Implementation Strategy

### MVP First (US1 + US2 + US8 on the memory store)

1. Phases 1–2 (setup, core, memory store, testkit, suites).
2. Phase 3 (OIDC + axum): browser login works.
3. Phase 4 (GitHub/Discord): provider independence proven by the shared suite.
4. Phase 5 (passkeys): passkey registration/login/recovery.
5. **STOP and validate**: `cargo test --workspace` green; example service logs in with OIDC and a passkey on `MemoryAuthStore`; demo.

### Incremental Delivery

- Add US4 (Postgres/SQLite) → sessions survive restarts; operators can end them.
- Add US3 (bearer) → audit-mcp/slam can migrate.
- Add US5, US6 → keel hooks, gh-audit, fathom kubeauth, slam kube.
- Add US7 → keel migration guide and compat migration; all P1 stories closed.
- Polish → llms.md fragments, guides, batch-end gate.

### Notes

- Every store adapter MUST invoke `session_store_conformance!` and (when it implements passkey ports) `passkey_store_conformance!`; every provider adapter MUST invoke `provider_conformance!`. A PR adding an adapter without the invocation fails review.
- No `danger_*` API ships without a test proving the default path rejects what the danger path accepts.
- Per CLAUDE.md verification policy: gate each task on its crate's `cargo test -p` and `cargo clippy -p`; the full `make check` + `integration` run happens once at T095.
- Commit after each task (small, signed commits via the gitops tool) — this planning pass itself makes no commits.
