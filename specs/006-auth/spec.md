# Feature Specification: Authentication and Session Crates

**Feature Branch**: `006-auth`

**Created**: 2026-11-05

**Status**: Implemented (2026-11-06; see `checklists/security.md` and `tasks.md` for deviations)

**Input**: User description: "OIDC/OAuth identity providers, JWT verification, opaque sessions with Postgres/SQLite/memory stores, cookies and CSRF, Axum extractors and layers, webhook HMAC, GitHub App tokens, Kubernetes service-account auth, and a testkit with a fake IdP and conformance drivers"

**Research**: `docs/research/01-auth-patterns.md` §0–§8 and "Recommended split"

## Context

Twelve sibling repos carry their own authentication stack, and no two agree. OpenID Connect is implemented four times (fathom `crates/web-auth`, fathom `src/backend/oidc`, nats-map `natsmap-auth`, finops `finops-oidc`) plus a fifth hand-written verifier in slam-usa `libs/oidc`; GitHub and Discord OAuth exist in fathom, viki, valheim-muninn and bopomofo; the GitHub App RS256 JWT minter is written four times (gh-audit `gh-core`, audit-mcp, viki, paws); the `cookie_value` header iterator is copied three times (fathom, slam gateway, bopomofo) and a Set-Cookie string builder five times; constant-time comparison is hand-rolled three times (slam, viki, valheim) where fathom and finops already use `subtle`; a `Secret(String)` newtype is declared six times. The copies drift in ways that matter: viki issues HS256 JWT session cookies valid 30 days with no revocation and derives PKCE from a UUID, nats-map relies on `SameSite` alone for CSRF, meilisearch configures an `hmac_key` nothing reads, gh-audit holds App private keys as plain `String`. This feature lifts the most mature copy of each pattern (fathom `web-auth` for the browser flow and conformance suite, slam `libs/oidc` for the JWKS cache and fake IdP, finops for the hardened verifier and origin-locked client, keel for sessions-in-Postgres and webhook HMAC) into one core and a set of adapters, with a conformance suite that every adapter passes. It depends on 002-config (`*_FILE` env loading, `SecretString`), 003-errors-health-testkit (`ApiError`, `Clock`, `RandomSource`, testkit conventions) and 005-server (layer composition, `/healthz`).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service author adds browser login with one provider and one store (Priority: P1)

A service author depends on `mbr-auth-axum` with the `oidc` and `postgres` features, sets `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET_FILE` and `PUBLIC_ORIGIN`, mounts the ready-made `/auth/login`, `/auth/callback` and `/auth/logout` routes, and protects handlers with the `SessionUser` extractor. Login redirects to the IdP with PKCE, state and nonce; the callback exchanges the code, verifies the ID token, maps claims to an `Identity`, issues an opaque session, and sets a `__Host-` cookie. Nothing in the service knows which IdP or store is in use.

**Why this priority**: This is the flow every web-facing sibling repo re-implements and the one most often implemented wrongly (viki). Everything else in the feature exists to make this flow correct once.

**Independent Test**: Run the example service against `mbr-auth-testkit`'s wiremock OIDC issuer with the in-memory store; a Playwright or `reqwest` client with a cookie jar completes login, reads a protected route, logs out, and is refused on the next request.

**Acceptance Scenarios**:

1. **Given** an unauthenticated browser, **When** it requests `/auth/login?return_to=/dash`, **Then** the response is a 303 to the IdP's authorization endpoint carrying `code_challenge_method=S256`, a `state`, a `nonce`, and a `PendingLogin` has been stored keyed by that state with the sanitized `return_to`.
2. **Given** the IdP redirects back with a valid `code` and the matching `state`, **When** `/auth/callback` runs, **Then** the ID token is verified (signature, `iss`, `aud`, `exp`, `nonce`), a session is created, `Set-Cookie: __Host-<name>=...; HttpOnly; Secure; SameSite=Lax; Path=/` is sent, and the browser is redirected to `/dash`.
3. **Given** a callback whose `state` is unknown, expired, or already consumed, **When** `/auth/callback` runs, **Then** the response is 400 with `{"error":"invalid_state"}` and no session is created.
4. **Given** a valid session cookie, **When** `POST /auth/logout` is called with a correct `Origin`, **Then** the session is removed from the store, the cookie is cleared, and if the provider advertises `end_session_endpoint` the browser is redirected there with `id_token_hint`.
5. **Given** `OIDC_ISSUER` points at an `http://` host that is not loopback, **When** the service starts, **Then** startup fails with a configuration error naming the variable.

---

### User Story 2 - Verified identity is independent of the provider (Priority: P1)

An operator switches a deployment from Keycloak to GitHub OAuth (or adds Discord with guild gating) by changing configuration and one feature flag. Role assignment is driven by `ClaimsConfig`/`RoleMapping` on the core `Identity`, so authorization code does not change.

**Why this priority**: "Agnostic core + adapters" is the constitution's first principle; the four provider adapters only earn their keep if the consumer sees one shape.

**Independent Test**: `mbr-auth-testkit::Driver` runs the same provider conformance suite against `FakeProvider`, `mbr-auth-oidc` (wiremock issuer), `mbr-auth-oauth::GitHub` and `mbr-auth-oauth::Discord` (wiremock APIs); all pass.

**Acceptance Scenarios**:

1. **Given** Keycloak claims with `realm_access.roles = ["keel-admin"]` and a `RoleMapping { claim: "realm_access.roles", admin: ["keel-admin"], .. }`, **When** `map_identity` runs, **Then** the `Identity` has role `Admin` and the dotted path was resolved without provider-specific code.
2. **Given** a `RoleMapping` with `required: ["app-access"]` and claims lacking that role, **When** `map_identity` runs, **Then** the result is `Err(AuthError::NotAMember)` and the callback answers 403.
3. **Given** the Discord provider with `DISCORD_REQUIRED_GUILD` set, **When** the user is not a member of that guild, **Then** `exchange` returns `NotAMember` and no session is issued.
4. **Given** any provider adapter, **When** `refresh` is called with a token the IdP rejects, **Then** the error is `RefreshError::Rejected` (session must end), and a network failure is `RefreshError::Transient` (session kept).
5. **Given** the GitHub provider, **When** `end_session` is called, **Then** it returns `None` (no RP-initiated logout) and the Axum logout route falls back to local-only logout.

---

### User Story 3 - API author protects a resource server with bearer tokens (Priority: P2)

An MCP or API author (audit-mcp shape) depends on `mbr-auth-jwt`, configures the issuer and the resource URL as audience, and applies the `AccessTokenVerifier` layer. Tokens are validated against a cached JWKS that survives key rotation and refuses to hammer the issuer when presented with garbage `kid`s. Failures produce the OAuth 2.1 `WWW-Authenticate` challenge with `resource_metadata`.

**Why this priority**: Unblocks 011-mcp; the JWKS cache algorithm (slam) and resource-server mapping (audit-mcp) are the two pieces nobody gets right the first time.

**Independent Test**: Unit tests drive `JwksCache` with an injected `Clock` and a wiremock JWKS endpoint counting fetches; `FakeProvider` forgeries (alg=none, wrong key, unknown kid, wrong aud, expired) are all rejected with the mapped status.

**Acceptance Scenarios**:

1. **Given** a cached key set younger than 15 minutes and a token with a known `kid`, **When** verification runs, **Then** no network fetch occurs.
2. **Given** a token with an unknown `kid`, **When** verification runs twice within 60 seconds, **Then** exactly one JWKS fetch occurs and both verifications fail with `Invalid`.
3. **Given** the IdP rotates keys, **When** a token signed by the new key arrives, **Then** the cache refetches once, verifies the token, and tokens signed by the still-published old key continue to verify.
4. **Given** the JWKS endpoint returns 500, **When** the soft age expires, **Then** the previous key set is kept and verification continues to succeed for known keys.
5. **Given** a request with no `Authorization` header, a request with an invalid token, and a request with a valid token lacking the required scope, **When** the layer runs, **Then** the responses are 401, 401 and 403 respectively, each carrying `WWW-Authenticate: Bearer resource_metadata="<url>"` and the 401s carrying `error="invalid_token"` where a token was present.
6. **Given** a token whose header `alg` is `HS256` or `none`, **When** verification runs, **Then** it is rejected before any key lookup.

---

### User Story 4 - Operator ends sessions and bounds their lifetime (Priority: P2)

An operator relies on `SessionPolicy` defaults (absolute 8h, idle 30m, per-user cap) and the sweeper to keep the store bounded, and bumps a user's `authz_epoch` (keel) to invalidate every session of that user after a role change, regardless of which store backs the service.

**Why this priority**: Sessions are the security boundary once login is done; viki's 30-day unrevocable JWT is the failure this prevents. Store adapters are only trustworthy if one conformance suite covers them all.

**Independent Test**: `mbr-auth-testkit::store_conformance!` runs against the in-memory, Postgres (`testcontainers`, `integration` feature) and SQLite (in-process) stores with an injected `Clock`; all pass with identical results.

**Acceptance Scenarios**:

1. **Given** a session created at T, **When** it is looked up at T+8h+1s, **Then** it is absent even if it was touched at T+7h59m.
2. **Given** a session last touched at T, **When** it is looked up at T+30m+1s, **Then** it is absent; at T+29m it is present and its `last_seen` advances.
3. **Given** `max_sessions_per_user = 5` and a sixth login, **When** the session is issued, **Then** the oldest session for that user is evicted and a `SessionEvent::Ended` is emitted for it.
4. **Given** sessions bound to `authz_epoch = 3`, **When** the user's epoch is bumped to 4, **Then** every lookup of those sessions returns `None` and the next login issues a session at epoch 4.
5. **Given** a stored token hash, **When** the store contents are inspected, **Then** no plaintext session token is present; the token is recoverable only from the client's cookie.
6. **Given** the sweeper runs, **When** expired rows exist, **Then** they are deleted and the count is emitted as a `tracing` event.

---

### User Story 5 - Service author verifies webhooks and mints GitHub App tokens (Priority: P2)

A service author receiving GitHub, Forgejo or Gitea webhooks depends on `mbr-auth-webhooks`, verifies the HMAC signature with constant-time comparison, rotates the secret with a grace window for the previous one, and dedupes by delivery id. A service acting as a GitHub App depends on `mbr-github-app` for the RS256 app JWT and a per-installation token cache.

**Why this priority**: Both are copied four to five times with subtle differences (viki's hand-written compare, gh-audit's plain-String key); neither blocks the browser flow.

**Independent Test**: Signature test vectors from the GitHub docs and recorded Forgejo payloads pass; a wrong secret, a stale previous secret outside the window, and a replayed delivery id fail. `mbr-github-app` mints a JWT with a fixed test key and `Clock` and the decoded claims match `iat = now-60`, `exp = now+540`, `iss = app_id`.

**Acceptance Scenarios**:

1. **Given** a GitHub payload and `x-hub-signature-256: sha256=<hex>`, **When** `verify` runs with the current secret, **Then** it succeeds; with a one-byte change in the body it fails with `SignatureMismatch`.
2. **Given** a secret rotation at T with a 24h window, **When** a payload signed with the previous secret arrives at T+23h it is accepted, at T+25h it is rejected.
3. **Given** the same `x-github-delivery` id twice, **When** the dedupe hook is installed, **Then** the second delivery returns `Duplicate` without invoking the handler.
4. **Given** an installation token cached with `expires_at`, **When** a token is requested within 60 seconds of expiry, **Then** a fresh token is fetched; otherwise the cached one is returned.
5. **Given** the App private key is loaded via `GITHUB_APP_PRIVATE_KEY_FILE`, **When** the config is `Debug`-printed, **Then** the key material is redacted.

---

### User Story 6 - Operator-side process authenticates to Kubernetes as a user (Priority: P3)

A controller (fathom shape) depends on `mbr-k8s-auth`, reads the projected service-account token with re-read on rotation, and applies the impersonation layer so requests carry `Impersonate-User` and `Impersonate-Group` for the acting user. If the acting principal cannot be determined the layer fails closed. Secret keys read from files are rejected when world-readable.

**Why this priority**: Narrow audience (fathom, slam) but a correctness hazard: a missing impersonation header silently escalates to the controller's own identity. Feeds 009-kube.

**Independent Test**: A tower `ServiceExt::oneshot` test asserts the headers are set and marked sensitive, and that a request without a principal is refused with `Forbidden` before reaching the inner service.

**Acceptance Scenarios**:

1. **Given** a projected SA token file that changes on disk, **When** the next request is built after the `TokenCell` refresh interval, **Then** the new token is used without restart.
2. **Given** a request with no `CurrentPrincipal` extension, **When** the impersonation layer runs, **Then** it returns an error and the inner client is never called.
3. **Given** a key file with mode `0644`, **When** `get_secret_key` runs, **Then** it fails with `InsecurePermissions`; with `0400` it succeeds and returns a `SecretBox<[u8; 32]>`.

---

### User Story 7 - Maintainer migrates fathom keel to the shared crates with no behaviour change (Priority: P1)

A maintainer replaces fathom's `crates/web-auth` and keel's session/webhook/kubeauth modules with the `mbr-auth-*` crates. The diff in fathom only removes code and swaps imports; cookie names, routes, JSON error bodies, Postgres schema (via a provided migration that renames to the shared table shape or adapts in place) and Keycloak role mapping are unchanged, so existing users stay logged in through the deploy.

**Why this priority**: The constitution's definition of done requires at least one sibling adoption with a code-removing diff; fathom is the source of most lifted patterns, so it is the proof the extraction lost nothing.

**Independent Test**: fathom's existing `web-auth/tests/common` `Driver` suite and keel's integration tests pass against the shared crates with only import changes; a session issued by the pre-migration binary is accepted by the post-migration binary.

**Acceptance Scenarios**:

1. **Given** fathom on the shared crates, **When** `cargo tree -p keel` runs, **Then** `web-auth` is absent and `mbr-auth-core`, `mbr-auth-oidc`, `mbr-auth-axum`, `mbr-auth-store-postgres`, `mbr-auth-webhooks` and `mbr-k8s-auth` are present.
2. **Given** a `__Host-fathom_session` cookie issued before migration, **When** the migrated service receives it, **Then** the session resolves (same SHA-256 hash, same table) and the user is not asked to log in again.
3. **Given** fathom's existing Keycloak realm export, **When** login runs with the `keycloak` claims preset, **Then** the resulting roles equal those the old `map_identity` produced for the same claims.
4. **Given** the migration diff, **When** reviewed, **Then** no line adds auth logic to fathom; additions are confined to `Cargo.toml` and configuration wiring.

---

### User Story 8 - End user signs in with a passkey (Priority: P1)

A user registers a passkey (platform or roaming authenticator) from their account page and afterwards signs in with it, with no password anywhere in the system. A service author gets this by enabling the `passkeys` feature and mounting the ready-made routes; the ceremonies, challenge storage, credential store and recovery codes come from the shared crate.

**Why this priority**: Passkeys are the owner's preferred primary credential and the strongest phishing-resistant option available. fathom's `crates/web-passkeys` and offroad's hand-rolled `webauthn-rs` admin login are two independent implementations today; lifting fathom's crate makes passkeys as cheap to adopt as OIDC.

**Independent Test**: The `webauthn-rs` software authenticator drives registration and authentication ceremonies end to end against `apps/example-service` in a test, including a recovery-code sign-in after the authenticator is "lost".

**Acceptance Scenarios**:

1. **Given** a signed-in user with no passkeys, **When** they complete `POST /auth/passkeys/register/start` and `/finish`, **Then** a credential is stored (credential id, public key, sign count, transports, created_at, nickname) bound to the user and the user is shown one-time recovery codes exactly once.
2. **Given** a registered passkey, **When** an anonymous browser completes `POST /auth/passkeys/login/start` and `/finish` with a valid assertion, **Then** a session identical in shape to an OIDC session is issued and the stored sign count is advanced.
3. **Given** an assertion whose sign count is lower than or equal to the stored value for an authenticator that reports counters, **When** `/finish` runs, **Then** the login is refused with code `credential_cloned` and the credential is flagged.
4. **Given** a challenge older than its TTL (default 5 minutes) or reused, **When** `/finish` runs, **Then** it is refused with `invalid_state` and the challenge is deleted.
5. **Given** a user who lost every authenticator, **When** they present an unused recovery code, **Then** a short-lived session limited to credential management is issued and that code is consumed.

### Edge Cases

- `return_to` is an absolute URL, protocol-relative `//evil`, or contains a backslash: `safe_return_path` rejects it and falls back to `/`.
- A callback arrives for a `PendingLogin` older than 10 minutes: treated as `invalid_state`; the pending entry is deleted.
- The browser sends two session cookies with the same name (path confusion): `cookie_value` takes the first and the request is otherwise unaffected; the `__Host-` prefix prevents this in secure deployments.
- `Origin` header is absent on a mutation (non-browser client with a cookie): `check_mutation` refuses unless a valid `x-csrf-token` is present; `Sec-Fetch-Site: cross-site` is refused regardless.
- A request carries both a Bearer API key and a session cookie: `Credential` resolves the Bearer and ignores the cookie (slam).
- The identity backend behind `Credential` is unreachable: the response is 502, not 401, so clients do not clear credentials.
- The IdP's discovery document omits `end_session_endpoint`: logout is local-only and still clears the cookie.
- Deployment is behind TLS termination on loopback (`PUBLIC_ORIGIN=http://localhost:8080`): cookies drop `Secure` and the `__Host-` prefix, and the OIDC https check is skipped; any other `http://` origin is a startup error.
- Clock skew between service and IdP: `IdTokenVerifier` applies a configurable leeway (default 60s) to `exp`/`nbf`/`iat`; it never disables `exp`.
- An `AccessTokenVerifier` receives a token with `scp` as a space-separated string instead of `scope` as an array: both encodings are accepted.
- The SQLite store is used from multiple connections: writes serialise through a single sqlx pool connection; the conformance suite covers concurrent issue/lookup.
- Postgres `authz_epoch` bump races a concurrent login: the login reads the epoch inside the same transaction that inserts the session, so a stale epoch session cannot be created after the bump commits.
- Previous webhook secret is unset: the rotation window is ignored and only the current secret is tried.
- JWKS contains a key with no `kid`: it is selectable only when the token also has no `kid` and exactly one such key exists.
- A passkey registration arrives for an `rp_id` that is not a registrable suffix of the request origin: refused at startup when configured, and at ceremony time by `webauthn-rs`.
- An authenticator does not report a sign counter (always 0): clone detection is skipped for that credential and noted in its record.
- The last remaining passkey is deleted while the user has no other sign-in method: refused with `last_credential` unless recovery codes exist.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-auth-core` MUST define `Identity { subject, issuer, email, display_name, roles, claims }`, `VerifiedIdentity { identity, id_token, access_token, refresh_token, expires_at }` (tokens as `SecretString`), and `Role` with `Owner | Admin | User` plus `#[non_exhaustive]` extension; `Debug` on all of them MUST redact tokens.
- **FR-002**: `mbr-auth-core::IdentityProvider` MUST be the fathom `web-auth` shape: `authorization_url(&PendingLogin) -> Url`, `exchange(code, &PendingLogin) -> Result<VerifiedIdentity>` (verifying PKCE and nonce), `refresh(&RefreshToken) -> Result<VerifiedIdentity, RefreshError::{Transient, Rejected}>`, `end_session(&VerifiedIdentity, post_logout_redirect) -> Option<Url>`, with no HTTP framework types in its signature.
- **FR-003**: `PendingLogin { state, nonce, pkce_verifier, return_to, created_at }` MUST be constructed only through `PendingLogin::new(&dyn RandomSource, &dyn Clock, return_to)`; `state` and `nonce` MUST be at least 32 random bytes base64url-encoded; `pkce_verifier` MUST be 43–128 unreserved characters per RFC 7636.
- **FR-004**: `mbr-auth-core::pkce` MUST implement S256 only and MUST pass the RFC 7636 Appendix B test vector (verifier `dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk` → challenge `E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM`) as a unit test (slam `pkce.rs`).
- **FR-005**: `mbr-auth-core::token` MUST provide `random_token(&dyn RandomSource) -> SecretString` (32 bytes, base64url) and `token_hash(&SecretString) -> TokenHash` (SHA-256, hex); stores MUST persist only `TokenHash`.
- **FR-006**: `mbr-auth-core::ct_eq` MUST wrap `subtle::ConstantTimeEq` for byte slices and `str`, returning `bool`, and be the only comparison used for tokens, state, nonce, CSRF tokens and HMACs across all crates in this feature.
- **FR-007**: `mbr-auth-core::SessionStore` MUST expose `insert(Session) -> Result<()>`, `find(&TokenHash) -> Result<Option<Session>>`, `touch(&TokenHash, now)`, `remove(&TokenHash)`, `remove_for_user(&UserId)`, `sweep(now) -> Result<u64>` and `authz_epoch(&UserId) -> Result<u64>` / `bump_authz_epoch(&UserId)`; `Session` MUST carry `token_hash, user_id, identity, created_at, last_seen, authz_epoch, refresh_token: Option<SecretString>`.
- **FR-008**: `SessionPolicy` MUST default to absolute lifetime 8h, idle timeout 30m, `max_sessions_per_user = 10`, sweeper interval 5m, and `SessionManager` (core, store-agnostic) MUST enforce them using an injected `Clock`, emit `SessionEvent::{Issued, Ended { reason }}` on a broadcast channel, and treat an `authz_epoch` mismatch as `Ended { reason: EpochBumped }`.
- **FR-009**: `mbr-auth-core` MUST ship `MemorySessionStore` (feature `mem`, default on) and `mbr-auth-store-postgres` / `mbr-auth-store-sqlite` MUST implement `SessionStore` with `sqlx`, providing embedded migrations creating `auth_sessions` and `auth_user_epochs` tables, and implementing `HealthCheck` from 003.
- **FR-010**: `mbr-auth-core::claims` MUST provide `map_identity(&Claims, &ClaimsConfig) -> Result<Identity>` with dotted-path lookup (e.g. `realm_access.roles`), `ClaimsConfig { subject, email, name, roles: RoleMapping }`, `RoleMapping { claim, owner, admin, user, required }` (keel), and a `ClaimsConfig::keycloak()` preset using `realm_access.roles`.
- **FR-011**: `mbr-auth-core::csrf::check_mutation(&RequestParts, &CsrfConfig) -> Result<(), CsrfError>` MUST accept a request only if `Origin` equals the configured public origin, `Sec-Fetch-Site` is absent or `same-origin`, and when an `x-csrf-token` header is present it equals the session's token under `ct_eq`; `safe_return_path(&str) -> String` MUST return only a same-origin absolute path (fathom `csrf.rs`).
- **FR-012**: `mbr-auth-jwt::JwksCache` MUST refresh when the requested `kid` is unknown or the set is older than `soft_age` (default 15m), MUST attempt at most one fetch per `fruitless_fetch_every` (default 60s) for unknown kids, MUST retain the previous key set when a fetch fails, and MUST take `Clock` and an HTTP client abstraction so tests run offline (slam `keys.rs`).
- **FR-013**: `mbr-auth-jwt::IdTokenVerifier` MUST allow only asymmetric algorithms (RS256/384/512, ES256/384, PS256/384/512), require header `alg` to equal the selected key's `alg`, require `exp`, `iss`, `aud`, `sub`, validate `nbf` with leeway (default 60s), require `azp == client_id` when `aud` has multiple values, and compare `nonce` with `ct_eq` (finops `token.rs`, slam `token.rs`).
- **FR-014**: `mbr-auth-jwt::AccessTokenVerifier` MUST validate `aud` against the configured resource URL, accept scopes from `scope` (string or array) or `scp`, and expose `challenge() -> HeaderValue` producing `Bearer resource_metadata="<url>"` plus `error`/`error_description` when a token was present; `AuthError::{Missing, Invalid, Forbidden}` MUST map to 401/401/403 via `ApiError` from 003 (audit-mcp `auth.rs`).
- **FR-015**: `mbr-auth-oidc` MUST implement `IdentityProvider` on `openidconnect` v4 with discovery (`ProviderMetadataWithLogout`), PKCE S256, CSRF state, nonce, `refresh` mapping to `Transient`/`Rejected`, `end_session` from metadata, optional `prompt=none` silent re-auth, and config from `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET(_FILE)`, `OIDC_SCOPES`, `OIDC_CA_FILE` via 002.
- **FR-016**: `mbr-auth-oidc` MUST offer a manual-endpoints mode when `OIDC_AUTHORIZATION_URL`, `OIDC_TOKEN_URL`, `OIDC_JWKS_URL` (and optional `OIDC_END_SESSION_URL`, `OIDC_USERINFO_URL`) are set, skipping discovery (slam).
- **FR-017**: `mbr-auth-oidc` MUST provide an `OriginLockedClient` option: requests only to the issuer's origin, redirects refused, response size cap (default 1 MiB) and timeout (default 10s), `https` required unless the host is loopback (finops `finops-oidc`).
- **FR-018**: `mbr-auth-oauth` MUST provide `GitHub` and `Discord` implementations of `IdentityProvider` (plain OAuth2 with PKCE and state), with Discord supporting `DISCORD_REQUIRED_GUILD` membership gating via the guilds API, env `GITHUB_CLIENT_ID/_SECRET(_FILE)`, `DISCORD_CLIENT_ID/_SECRET(_FILE)` (fathom adapters).
- **FR-019**: `mbr-auth-axum::CookieConfig` MUST derive attributes from `PUBLIC_ORIGIN`: name prefixed `__Host-` and `Secure` when the origin is `https` or non-loopback, `HttpOnly` always, `Path=/`, `SameSite=Lax` default with `Strict` option; it MUST provide `cookie_value(&HeaderMap, name) -> Option<&str>` and `set_cookie`/`clear_cookie` builders replacing the five hand-written variants.
- **FR-020**: `mbr-auth-axum` MUST provide `AuthState` (obtained via `FromRef`), `SessionUser(Arc<Session>)` as `FromRequestParts` that reuses a request extension when present and otherwise answers 401 with body `{"error":"unauthenticated","loginUrl":"<login path>"}`, and `CsrfLayer` that passes safe methods (GET, HEAD, OPTIONS), otherwise requires a session (401) and `check_mutation` (403), inserting `SessionUser` as an extension (fathom `extract.rs`).
- **FR-021**: `mbr-auth-axum::Credential` MUST resolve `Authorization: Bearer <api-key>` before the session cookie, return `Credential::{Session, ApiKey}`, answer 401 when neither resolves, and answer 502 when the configured identity backend is unreachable (slam gateway).
- **FR-022**: `mbr-auth-axum::PrincipalLayer` MUST insert `CurrentPrincipal` (`Principal::{Session(Identity), ApiKey(KeyId), Anonymous}`) as a request extension for every request without rejecting any, so handlers and GraphQL guards can decide (nats-map).
- **FR-023**: `mbr-auth-axum::routes(AuthState) -> Router` MUST mount `GET /auth/login` (`return_to` query, sanitized), `GET /auth/callback`, `POST /auth/logout` and `GET /auth/me` (current `Identity` as JSON) under a configurable prefix, all using the core `IdentityProvider` and `SessionStore` through `Arc<dyn ...>`.
- **FR-024**: `mbr-auth-axum` MUST offer a `tower-sessions` feature providing a `SessionStore`-backed `tower_sessions::SessionStore` so nats-map can adopt without changing its session middleware.
- **FR-025**: `mbr-auth-webhooks` MUST provide `verify(scheme, &HeaderMap, body, &Secrets) -> Result<(), WebhookError>` for `Scheme::{GitHubSha256, ForgejoGitea, GenericHeader(name)}`, `Secrets { current: SecretString, previous: Option<(SecretString, valid_until)> }` honouring the rotation window, and a `DeliveryDedupe` trait with an in-memory implementation keyed by delivery id (keel `hooks.rs`, viki).
- **FR-026**: `mbr-github-app` MUST mint RS256 App JWTs with `iat = now - 60`, `exp = now + 540`, `iss = app_id`, hold the private key as `SecretBox`, cache installation tokens per installation id with refresh 60s before `expires_at`, and resolve the installation id for an owner when not configured (gh-audit `gh-core`).
- **FR-027**: `mbr-k8s-auth` MUST provide `ServiceAccountToken` that re-reads `/var/run/secrets/kubernetes.io/serviceaccount/token` on an interval (`TokenCell`), an `ImpersonationLayer` that sets `Impersonate-User`/`Impersonate-Group` from `CurrentPrincipal`, marks them `sensitive`, and fails closed when no principal is present, and `get_secret_key(path) -> Result<SecretBox<[u8; 32]>>` refusing files whose mode grants group or other access (fathom `kubeauth.rs`, keel MasterKey).
- **FR-028**: `mbr-auth-testkit` MUST provide `FakeProvider` (in-process issuer: claims builder, forgeries `alg=none`, wrong key, unknown `kid`, `rotate_keys()`, staged codes and staged errors; slam `fake.rs`), `provider_conformance!` and `store_conformance!` suites (fathom `Driver`), a `wiremock` OIDC issuer helper (nats-map `tests/oidc.rs`), and fixed RSA/EC test keys; every adapter crate in this feature MUST invoke the matching suite in its own tests.
- **FR-029**: All crates MUST emit `tracing` spans named `auth.login`, `auth.callback`, `auth.exchange`, `auth.verify_token`, `auth.jwks_fetch`, `auth.session_issue`, `auth.session_end`, `auth.webhook_verify` with `auth.provider`, `auth.issuer` and `enduser.id` attributes, and MUST never log tokens, secrets or cookie values.
- **FR-030**: Every secret in this feature (client secrets, refresh tokens, session tokens, HMAC secrets, App private keys, SA tokens) MUST be `SecretString`/`SecretBox` end to end and loadable from `*_FILE` through 002; `mbr-auth-core` MUST re-export `secrecy::SecretString`.
- **FR-031**: Each crate's error type MUST be a `#[non_exhaustive]` `thiserror` enum convertible into 003's `ApiError`; browser-facing errors MUST use the stable codes `unauthenticated`, `forbidden`, `invalid_state`, `not_a_member`, `csrf_rejected`.
- **FR-032**: Cargo features MUST gate every adapter: `mbr-auth-axum` features `oidc`, `oauth-github`, `oauth-discord`, `postgres`, `sqlite`, `tower-sessions`; `mbr-auth-oidc` feature `origin-locked`; `mbr-auth-store-*` feature `integration` for container tests. Default features MUST be `mem` only.
- **FR-033**: The feature MUST ship `docs/guides/auth-migration.md` covering fathom, nats-map, slam, viki and gh-audit, each as a checklist whose expected diff removes code, and noting the behaviour changes viki (HS256 JWT → opaque sessions, UUID PKCE → S256, CSRF added) and nats-map (CSRF beyond `SameSite`) will see.
- **FR-034**: `mbr-auth-passkeys` MUST lift fathom `crates/web-passkeys` as the WebAuthn adapter on `webauthn-rs`: `PasskeyStore` trait (`insert_credential`, `credentials_for_user`, `find_by_credential_id`, `update_sign_count`, `flag_cloned`, `delete`, `rename`), `ChallengeStore` trait with TTL (default 5m, single use), `RecoveryCodes` (10 codes, stored as `token_hash`, consumed on use, regenerable), `Ceremonies { register_start/finish, login_start/finish }` free of HTTP types, and `rp_id`/`rp_origin` configuration validated at startup.
- **FR-035**: `mbr-auth-passkeys` MUST require user verification by default (`UserVerificationPolicy::Required`), prefer resident keys, record `transports`, `backup_eligible`/`backup_state`, and refuse an assertion whose sign count does not increase for counter-reporting authenticators with error code `credential_cloned`.
- **FR-036**: `mbr-auth-core` MUST ship `MemoryPasskeyStore` and `MemoryChallengeStore`; `mbr-auth-store-postgres` / `-sqlite` MUST implement both with embedded migrations (`auth_passkeys`, `auth_challenges`, `auth_recovery_codes`), and `mbr-auth-testkit` MUST provide `passkey_store_conformance!` plus a software-authenticator harness so ceremonies run offline against every store.
- **FR-037**: `mbr-auth-axum` feature `passkeys` MUST mount `POST /auth/passkeys/register/{start,finish}` (session required, CSRF checked), `POST /auth/passkeys/login/{start,finish}` (anonymous), `GET/DELETE/PATCH /auth/passkeys` for listing, deleting and renaming, and `POST /auth/recovery` for recovery-code sign-in issuing a `Scope::CredentialManagement` session; the passkey session MUST be indistinguishable from an OIDC session to downstream extractors.
- **FR-038**: Passwords remain out of scope: an Argon2id adapter (finops `keys.rs`) is reserved as `mbr-auth-password` for a later feature and MUST NOT be started here.

### Key Entities

- **Identity**: the provider-agnostic verified user: subject, issuer, email, display name, roles, raw claims. Produced by `map_identity`, consumed by every extractor and guard.
- **VerifiedIdentity**: `Identity` plus the provider tokens (redacted) and expiry; the output of `exchange`/`refresh`.
- **PendingLogin**: the per-attempt state (state, nonce, PKCE verifier, return_to, created_at) living between `/auth/login` and `/auth/callback`; single-use, 10-minute lifetime.
- **Session**: a server-side record keyed by `TokenHash`, carrying `Identity`, timestamps, `authz_epoch` and optional refresh token; the only thing a cookie refers to.
- **SessionPolicy**: absolute lifetime, idle timeout, per-user cap and sweeper interval; enforced by `SessionManager` over any `SessionStore`.
- **IdentityProvider**: the port implemented by OIDC, GitHub, Discord and `FakeProvider`.
- **SessionStore**: the port implemented by memory, Postgres and SQLite.
- **JwksCache**: issuer key set with soft age, fruitless-fetch throttle and failure retention.
- **Credential / Principal**: what a request authenticated as (session, API key, anonymous) for handlers and GraphQL guards.
- **WebhookSecrets**: current and previous HMAC secret with the previous one's validity cutoff.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: `provider_conformance!` passes against four providers (fake, OIDC, GitHub, Discord) and `store_conformance!` and `passkey_store_conformance!` against three stores (memory, Postgres, SQLite) with no adapter-specific skips; passkey registration and login ceremonies pass against all three using the software authenticator.
- **SC-002**: fathom's migration to the shared crates is a diff with net negative lines in fathom, zero added auth logic, and all existing fathom auth tests green; a pre-migration session cookie remains valid after deploy.
- **SC-003**: Every forgery in `FakeProvider` (alg=none, wrong key, unknown kid, wrong aud, wrong nonce, expired, nbf in future, HS256 header) is rejected by `IdTokenVerifier` and `AccessTokenVerifier` with the documented error, and the suite runs offline in under 5 seconds.
- **SC-004**: `cargo test --workspace --all-features` for this feature passes offline; Postgres tests run only under `--features integration`.
- **SC-005**: A new service goes from zero to a working `/auth/login` → protected route → `/auth/logout` flow by adding one dependency line, four environment variables and under 15 lines of wiring, as demonstrated by `apps/example-service`.
- **SC-006**: Across the sibling repos the migration guide targets, the count of hand-written constant-time compares, `cookie_value` copies, Set-Cookie builders and GitHub App JWT minters reaches zero; `grep` for `Secret(String)` newtypes in those repos' auth paths returns nothing.
- **SC-007**: Known gaps are closed on migration: viki has no HS256 session JWT and no UUID PKCE, nats-map mutations are refused without a matching `Origin`, meilisearch's `hmac_key` is either used through `mbr-auth-webhooks` or deleted, gh-audit's App key is a `SecretBox`.

## Assumptions

- 002-config provides env loading with the `*_FILE` convention and `SecretString` construction; 003 provides `Clock`, `RandomSource`, `ApiError`, `HealthCheck` and the testkit macro conventions; 005-server provides the layer composition into which `CsrfLayer`, `PrincipalLayer` and `routes()` are inserted. This spec reuses them and does not redefine them.
- Session tokens are opaque and server-side everywhere; stateless signed-cookie sessions (viki JWT, knock-knock HMAC) are not offered as an adapter. If a consumer needs stateless sessions it is a new spec.
- The Postgres and SQLite stores share one schema shape; fathom keel's existing table is migrated with a provided SQL migration rather than supported in place forever.
- Keycloak remains the primary OIDC issuer (`auth.boop.ninja`, realm `boop-ninja`); the `keycloak()` claims preset reflects it, and a Keycloak-specific adapter crate is not needed.
- Passkeys are a primary credential, not a second factor: a user may have passkeys only, OIDC only, or both; offroad's passkey-only admin model is supported by enabling `passkeys` without any OIDC provider.
- Discord Ed25519 interaction signatures (no sibling repo uses them today) are not part of `mbr-auth-webhooks` in this feature.
- Authorization policy (Cedar in nats-map, `Caller.can` in offroad) stays in the consuming repo; this feature stops at `CurrentPrincipal` and `Role`.
- Playwright coverage of the browser flow lives with the example frontend in 012-ts-packages; this feature's E2E uses an HTTP client with a cookie jar.
- [NEEDS CLARIFICATION: Should the default `SameSite` for the session cookie be `Lax` (fathom, nats-map, slam; required for the top-level OIDC redirect to carry the cookie) or `Strict` (finops, offroad; requires a Lax login cookie or a landing page)? `Lax` is assumed.]
