# Research: Authentication and Session Crates

Decisions resolved before design. Each entry: decision, rationale, alternatives. Items marked **FLAGGED** are assumptions the user should confirm before implementation starts.

## R1. Session cookie `SameSite` default — **FLAGGED**
- **Decision (assumed)**: Session cookie `__Host-<name>` is `SameSite=Lax`. A second, JavaScript-readable cookie `__Host-<name>-csrf` is `SameSite=Strict`. `CookieConfig::same_site(SameSite::Strict)` switches the session cookie to `Strict` for deployments that provide a landing page.
- **Rationale**: The OIDC callback is a top-level cross-site navigation from the IdP; with `Strict` the browser would omit the freshly set cookie on the `return_to` redirect chain in some browsers and the user would appear logged out until the next navigation (the finops/offroad "Lax login cookie or landing page" workaround). `Lax` matches fathom, nats-map and slam, the three repos US7 migrates. CSRF protection does not rest on `SameSite`: FR-011 `check_mutation` (Origin + Sec-Fetch-Site + token) is mandatory for every mutation, so the CSRF cookie can be `Strict` (it is only ever read by same-site scripts) without affecting the login flow. The spec's own `[NEEDS CLARIFICATION]` assumes `Lax`; this plan goes with it and the user is asked to confirm.
- **Alternatives**: `Strict` everywhere (breaks the callback redirect UX); `None` (requires `Secure` and widens exposure for no sibling use case).

## R2. CSRF token derivation (no new column)
- **Decision**: The per-session CSRF token is `hex(SHA-256("mbr-auth-csrf-v1" || token_hash_bytes))`. It is returned by `GET /auth/me` as `csrfToken` and set in the `__Host-<name>-csrf` cookie (not `HttpOnly`). `check_mutation` compares `x-csrf-token` to the derived value with `ct_eq`.
- **Rationale**: Deriving from the stored `token_hash` keeps the fathom keel `auth_sessions` row shape unchanged (US7 AS2: pre-migration sessions stay valid), needs no extra storage, and knowing the CSRF token does not reveal the session token (SHA-256 preimage). The session token itself is never readable by scripts.
- **Alternatives**: store a random `csrf_token` column (schema change for fathom); use the session token (would expose it to JS, defeating `HttpOnly`); signed double-submit with a server key (new key to manage).

## R3. JWT library: `jsonwebtoken` 10 with the `rust_crypto` backend
- **Decision**: `jsonwebtoken = { version = "10", default-features = false, features = ["rust_crypto"] }`.
- **Rationale**: 10 is the maintained line; its pluggable backend lets us pick the pure-Rust `rsa`/`p256`/`p384` stack and avoid `aws-lc-rs` (a C build dependency that complicates the cargo-chef/distroless pipeline and MSRV pinning). `deny.toml` from 001 already bans OpenSSL; staying pure-Rust keeps `cargo deny` quiet. 9.x is still common in the sibling repos (finops, slam, audit-mcp) but is on `ring` only and will not receive new algorithm/backend work. The `DecodingKey::from_jwk` + `Validation::algorithms` API we need is identical in 9 and 10, so the slam/finops code ports without rewrite.
- **Alternatives**: `jsonwebtoken` 9 (ring; fine today, dead-end); `josekit` (OpenSSL); hand-rolled with `rsa`/`p256` (more code to audit).

> **Implementation note (T001):** crates.io has `jsonwebtoken` 11.1.0 (MSRV 1.88); 10 is superseded. Used with `default-features = false, features = ["rust_crypto", "use_pem"]`. It pins `rsa` 0.9 and `p256` 0.13, which carry RUSTSEC-2023-0071 / RUSTSEC-2026-0387 (private-key timing side channels, no fix). Both are ignored in `deny.toml` with reasons: services only verify with public keys.

## R4. ID-token verification in `mbr-auth-oidc`
- **Decision**: In discovery mode `mbr-auth-oidc` uses `openidconnect` 4's `IdTokenVerifier` configured with the same asymmetric allowlist (`set_allowed_algs`), nonce check and `azp` rule, because the library already performs them during `exchange_code`. In manual-endpoints mode (FR-016) and for every `AccessTokenVerifier` use, the hardened `mbr-auth-jwt` verifier is used directly. Both paths run the identical `FakeProvider` forgery suite in `mbr-auth-testkit` (SC-003), so neither can be laxer than the other.
- **Rationale**: Verifying twice costs CPU for no gain; verifying only with `mbr-auth-jwt` would mean bypassing `openidconnect`'s built-in checks, which is more code and more risk. Conformance tests, not shared code, guarantee parity.
- **Alternatives**: always re-verify through `mbr-auth-jwt` (double work); drop `openidconnect` entirely and do OIDC by hand on `oauth2` (loses discovery, metadata typing and `end_session_endpoint` handling).

## R5. `openidconnect` 4 / `oauth2` 5 HTTP client
- **Decision**: Use `reqwest` 0.12 with `default-features = false, features = ["rustls-tls", "json", "http2"]` through `openidconnect`'s `reqwest` feature, with `redirect(Policy::none())` always (the libraries require it). `OriginLockedClient` (FR-017, feature `origin-locked`) wraps `reqwest` with: host must equal the issuer's host, scheme `https` unless loopback, timeout 10 s, response body cap 1 MiB, no redirects. `OIDC_CA_FILE` adds a root certificate to the client.
- **Rationale**: One HTTP stack for the workspace (005 and 003 already pick rustls); `openidconnect` 4 accepts any `AsyncHttpClient`, so the origin lock is a thin adapter rather than a fork.
- **Alternatives**: `hyper` directly (finops did this; more code); `ureq` (blocking).

> **Implementation note (T001):** `openidconnect` 4.1 and `oauth2` 5.0 depend on `reqwest` 0.12 when their HTTP features are on, while the workspace is on 0.13. Both are pulled with `default-features = false` and no `reqwest` feature; `mbr-auth-oidc` implements `oauth2::AsyncHttpClient` over the workspace `reqwest`, which is exactly the `OriginLockedClient` of FR-017. One reqwest copy in the tree.

## R6. PKCE
- **Decision**: S256 only. `pkce::Verifier::new(&dyn RandomSource)` draws 32 bytes and base64url-encodes them (43 chars, inside RFC 7636's 43–128 and its unreserved alphabet). `pkce::challenge(&Verifier) -> Challenge` is `base64url(SHA-256(verifier))` without padding. Unit test pins the RFC 7636 Appendix B vector: verifier `dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk` → challenge `E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM`. `plain` is not implemented and there is no `danger_` opt-in for it.
- **Rationale**: FR-004; viki's UUID-derived verifier is the failure mode this closes. Both `openidconnect` and `oauth2` accept a caller-supplied `PkceCodeVerifier`, so the core type is the single source.

## R7. Token generation and hashing
- **Decision**: `random_token(&dyn RandomSource) -> SecretString` is 32 random bytes, base64url no-pad (43 chars). `token_hash(&SecretString) -> TokenHash` is unsalted SHA-256 rendered as 64 lowercase hex chars; `TokenHash` is a newtype with `Display`, `FromStr`, `sqlx::Type` (behind the store crates' features). Stores persist only `TokenHash`.
- **Rationale**: 256 bits of entropy makes salting and slow hashing unnecessary (there is nothing to brute-force); SHA-256 hex is exactly what fathom keel stores today, which is what keeps pre-migration cookies valid (US7 AS2). Lookups are by hash equality in the store, so timing of the comparison does not leak the token; direct comparisons elsewhere still go through `ct_eq`.
- **Alternatives**: HMAC with a server key (adds a key to manage and breaks fathom compatibility); Argon2 (pointless for 256-bit random input, and 100 ms per request).

## R8. Session rotation and touch granularity
- **Decision**: A brand-new token is issued on every login (OIDC callback, passkey finish, recovery); no client-supplied token is ever accepted as a pre-login session, so fixation is impossible. `SessionManager::rotate(&TokenHash) -> Session` is provided for callers that elevate privilege within a session; the ready-made routes do not call it. `touch` writes `last_seen` at most once per `touch_granularity` (default 60 s), which keeps US4 AS2 exact (29 m vs 30 m 1 s) while avoiding a write on every request.
- **Rationale**: fathom's `session.rs` behaviour; nothing in the spec asks for rotation on refresh.
- **Alternatives**: rotate on every request (store write per request, breaks concurrent tabs); rotate on IdP refresh (no security benefit, the cookie never leaves the browser).

## R9. Where policy lives: manager vs store
- **Decision**: `SessionStore` is dumb storage. `SessionManager` (core) computes `expires_at = created_at + absolute` and `idle_expires_at = last_seen + idle` and hands both to the store (`Session` carries them; `touch(hash, now, idle_until)`). `sweep(now)` in every store is one statement: delete rows with `expires_at <= now OR idle_expires_at <= now`. `authz_epoch` is checked by the manager on every `find` (session epoch != current user epoch → `Ended { reason: EpochBumped }` and removal).
- **Rationale**: The conformance suite can then assert identical behaviour across memory/Postgres/SQLite without each store re-implementing the policy arithmetic; it is also why the Postgres store can do the epoch read and session insert in one transaction (edge case in spec).
- **Alternatives**: stores receive `SessionPolicy` (three copies of the arithmetic to keep in sync).

## R10. Pending logins and WebAuthn challenges share one store
- **Decision**: One core trait `ChallengeStore` with a `Challenge { id, kind: ChallengeKind::{OidcLogin, PasskeyRegister, PasskeyLogin}, user_id: Option<UserId>, payload: serde_json::Value, created_at, expires_at }` record, `insert`, `take(id, now)` (single-use: returns and deletes atomically; expired entries are deleted and reported as absent), `sweep(now)`. `PendingLogin` is stored with `id = state`, TTL 10 min; passkey ceremonies with `id = challenge id`, TTL 5 min.
- **Rationale**: Both are "short-lived, single-use, server-side blob keyed by a random id". One trait, one memory impl, one table (`auth_challenges`), one conformance section instead of two. The payload is opaque JSON so store adapters never depend on `webauthn-rs` or `openidconnect`.
- **Alternatives**: separate `PendingLoginStore` (duplicate); encrypted stateless cookie for `PendingLogin` (needs a key; the spec says "stored keyed by that state").

## R11. Identity for passkey logins: `UserDirectory`
- **Decision**: A passkey assertion yields a `credential_id` → `user_id`, but a session needs an `Identity`. Core gets a small `UserDirectory` trait: `upsert(&Identity)` (called on every OIDC/OAuth callback and on recovery-code use) and `find(&UserId) -> Option<Identity>` (called by passkey login). Memory impl in core, table `auth_users` in the store adapters. Passkey-only deployments (offroad shape) seed the directory with `upsert` at bootstrap.
- **Rationale**: Without it passkeys cannot produce "a session identical in shape to an OIDC session" (US8 AS2). Snapshotting the identity on the credential row instead would go stale on role changes and duplicate per credential.
- **Alternatives**: store `Identity` on `auth_passkeys` (stale, duplicated); make the consumer provide a resolver closure (every adopter writes the same code).

## R12. Passkey store traits live in `mbr-auth-core`
- **Decision**: `PasskeyStore`, `ChallengeStore`, `RecoveryCodeStore` traits and their plain records (`PasskeyCredential`, `Challenge`, `RecoveryCode`) are defined in `mbr-auth-core::passkeys` with the memory implementations; `mbr-auth-passkeys` re-exports them and owns the `webauthn-rs` ceremonies. The stored credential is the serialized `webauthn_rs::prelude::Passkey` as JSON in an opaque `public_key` column plus denormalised columns the store needs to query (`credential_id`, `user_id`, `sign_count`, flags).
- **Rationale**: FR-036 needs memory impls in core and both store crates implementing the traits; putting the traits in `mbr-auth-passkeys` would make core (or the store crates) depend on `webauthn-rs`, violating Principle I. FR-034's "PasskeyStore trait" is satisfied by the re-export.

## R13. `webauthn-rs` 0.5 configuration
- **Decision**: `webauthn-rs = { version = "0.5", features = ["danger-allow-state-serialisation"] }`. The `danger-allow-state-serialisation` feature is required: `PasskeyRegistration` / `PasskeyAuthentication` state must survive between the `start` and `finish` HTTP requests, and with the Postgres/SQLite `ChallengeStore` that means serialising it. The state is stored server-side only, keyed by a random challenge id, never sent to the client, so the hazard the feature name warns about (client-held state) does not apply. User verification: ceremony options are generated with `UserVerificationPolicy::Required` and resident key `Preferred` (via the `webauthn-rs-core` policy hooks the 0.5 builder exposes), and `finish` additionally refuses an assertion whose `user_verified()` flag is false (`user_verification_required`). `PasskeyConfig::danger_user_verification_preferred()` is the only relaxation and is named per the hardening rule. `AttestedPasskey` (attestation CA lists) is not used: no sibling repo needs attestation and it excludes most platform authenticators. `allow_subdomains` is off by default; `rp_id` must equal the `PUBLIC_ORIGIN` host or be a registrable suffix of it, checked at startup.
- **Rationale**: FR-035 and the "UV required" rule; `webauthn-rs`'s `Passkey` type defaults to UV *preferred*, so the policy is set explicitly. `webauthn-rs` is the only maintained Rust WebAuthn implementation and is what fathom and offroad already use.
- **Alternatives**: `webauthn-rs-proto` + hand-rolled verification (never).

> **Implementation note (T001):** `webauthn-rs`, `webauthn-rs-proto` and `webauthn-authenticator-rs` are at 0.6.2 (MSRV 1.89); 0.5 is not the current line. Feature names are unchanged (`danger-allow-state-serialisation`, `softpasskey`).

## R14. Software authenticator for tests
- **Decision**: `webauthn-authenticator-rs` (same workspace/version line as `webauthn-rs` 0.5) `SoftPasskey` behind `mbr-auth-testkit` feature `passkeys`, wrapped as `SoftAuthenticator { new(uv: bool), register(&CreationChallengeResponse) -> RegisterPublicKeyCredential, authenticate(&RequestChallengeResponse) -> PublicKeyCredential, set_counter(u32), clone_authenticator() }`. `clone_authenticator()` duplicates the key material with the current counter so the `credential_cloned` path (US8 AS3) is testable; `SoftPasskey::new(false)` produces assertions with UV unset for the `user_verification_required` test.
- **Rationale**: Runs offline, deterministic with an injected RNG, and is maintained by the `webauthn-rs` authors so protocol changes land together.

## R15. Recovery codes
- **Decision**: 10 codes per set. Each code is 16 characters from the Crockford base32 alphabet (80 bits), displayed as `XXXXXXXX-XXXXXXXX`. Normalisation before hashing: uppercase, strip `-` and whitespace, map `O→0`, `I→1`, `L→1`. Stored as `token_hash(normalised)` in `auth_recovery_codes`; a code is consumed by a single `UPDATE ... SET used_at = now WHERE code_hash = $1 AND used_at IS NULL` (returns 0 rows → `invalid_recovery_code`). Codes are shown exactly once: on the first passkey registration and on `POST /auth/recovery/regenerate`, which replaces the whole set. A recovery sign-in issues a session with `scope = CredentialManagement`, absolute and idle lifetime 15 min.
- **Rationale**: 80 bits makes offline brute force of the unsalted SHA-256 infeasible, unlike 40–50-bit formats; Crockford avoids transcription errors from printed codes. Single-row conditional update makes consumption atomic in every store.

## R16. Keycloak role claim path
- **Decision**: `ClaimsConfig::keycloak()` reads realm roles from `realm_access.roles`; `ClaimsConfig::keycloak_client(client_id)` reads client roles from `resource_access.<client_id>.roles`. Dotted paths are resolved by `claims::lookup(&Value, "a.b.c")`; a path segment that contains a dot (client ids like `keel.boop.ninja`) is written with the `["keel.boop.ninja"]` bracket form, which the resolver also accepts. `RoleMapping::required` gates membership (`NotAMember` → 403 `not_a_member`).
- **Rationale**: fathom keel's `RoleMapping` targets realm roles (US7 AS3); `bna-apps-core` provisions both realm and client roles, so the client variant costs one preset and avoids a Keycloak-specific crate.

## R17. Discord guild gating
- **Decision**: `Discord::exchange` calls `GET https://discord.com/api/v10/users/@me` then, when `DISCORD_REQUIRED_GUILD` is set, `GET /users/@me/guilds`, and returns `AuthError::NotAMember` if the guild id is absent. Scopes `identify email guilds` are requested only when gating is on (`identify email` otherwise).
- **Rationale**: fathom's adapter; minimal scopes by default.

## R18. Webhook schemes
- **Decision**: `Scheme::GitHubSha256` reads `x-hub-signature-256: sha256=<hex>`; `Scheme::ForgejoGitea` reads `x-gitea-signature`/`x-forgejo-signature` (hex, no prefix; either header accepted); `Scheme::GenericHeader(name)` reads `<name>` as hex. All are HMAC-SHA256 over the raw body via `hmac`+`sha2`, compared with `ct_eq`. `Secrets::previous` is tried only when `now < valid_until`. Delivery ids come from `x-github-delivery` / `x-gitea-delivery` / `x-forgejo-delivery`; `MemoryDedupe` keeps a bounded LRU (default 10 000 ids, 24 h TTL via `Clock`).
- **Rationale**: keel `hooks.rs` plus viki's dedupe, generalised.

## R19. GitHub App JWT and installation cache
- **Decision**: RS256 via `mbr-auth-jwt`'s signing helper (`jsonwebtoken` `EncodingKey::from_rsa_pem`), claims `iat = now - 60`, `exp = now + 540`, `iss = app_id`, with `Clock` injected. `InstallationTokens` caches `(installation_id → token, expires_at)` behind a `Mutex<HashMap>`, refreshes when `expires_at - now <= 60 s`, and resolves `installation_id` for an owner via `GET /orgs/{owner}/installation` then `GET /users/{owner}/installation`. `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY(_FILE)`, `GITHUB_APP_INSTALLATION_ID` (optional), `GITHUB_API_URL` (default `https://api.github.com`, for GHES).
- **Rationale**: gh-audit `gh-core`, with the key held as `SecretBox<Vec<u8>>`.

## R20. Kubernetes SA token and impersonation
- **Decision**: `TokenCell::new(path, interval)` reads the projected token, caches it as `SecretString`, re-reads when `interval` (default 60 s) elapsed on the next `get()`; no background task. `ImpersonationLayer` reads `CurrentPrincipal` from request extensions; `Principal::Session(identity)` → `Impersonate-User: <identity.subject>` plus one `Impersonate-Group` per role (prefixed `mbr:` by default, configurable), `Principal::ApiKey` → configurable mapping, `Anonymous`/absent → `K8sAuthError::NoPrincipal`, inner service not called. Headers are marked `set_sensitive(true)`. `get_secret_key(path)` requires exactly 32 bytes and mode `& 0o077 == 0`.
- **Rationale**: fathom `kubeauth.rs`, keel `MasterKey`.

## R21. Store crates: `sqlx` 0.9, two crates, one schema
- **Decision**: `mbr-auth-store-postgres` (`sqlx` features `postgres`, `runtime-tokio`, `tls-rustls`, `json`, `uuid`, `time`) and `mbr-auth-store-sqlite` (`sqlite`, `runtime-tokio`, `json`, `time`), each with `sqlx::migrate!()` embedded migrations and a `*AuthStore::connect(&DatabaseConfig)` / `::from_pool(Pool)` constructor. `DatabaseConfig` comes from 002 (FR-007a). SQLite opens with `journal_mode=WAL`, `busy_timeout=5s`, `max_connections=1` for writes. Health: `SELECT 1` as `HealthCheck`. A compat migration `migrations/compat/fathom_keel_to_mbr.sql` is shipped but not embedded; it renames keel's existing table/columns onto the shared shape.
- **Rationale**: Constitution Principle I database exception; `sqlx` 0.9 is the current line at the time of writing (verify on crates.io at task T003 and fall back to 0.8 if 0.9 is not yet released; the APIs used are identical).
- **Alternatives**: one crate with two features (feature-combination explosion in CI and in `sqlx::migrate!` paths); `sea-orm`/`diesel` (not the workspace choice).

> **Implementation note (T001):** `sqlx` 0.9.0 is on crates.io (MSRV 1.94) and is what the stores use, with `runtime-tokio`, `tls-rustls-ring`, `migrate`, `time`, `json`, `uuid` and the driver feature. Integration tests use `testcontainers` 0.27 + `testcontainers-modules` 0.15 (0.23 predates the current API).

## R22. `tower-sessions` 0.14 adapter
- **Decision**: Feature `tower-sessions` in `mbr-auth-axum` implements `tower_sessions::SessionStore` over `Arc<dyn SessionStore>`, mapping `Record.id` through `token_hash` and storing the record's `data` under a `tower_sessions` key in the session's `identity.claims` extension bag. nats-map keeps its middleware; no ready-made routes depend on this adapter.
- **Rationale**: FR-024; keep it a thin shim, not a second session system.

> **Implementation note (T001):** `tower-sessions` is at 0.15.0; used with `default-features = false, features = ["axum-core"]`.

## R23. Refresh tokens at rest — **FLAGGED**
- **Decision (assumed)**: `Session.refresh_token` is stored as-is in `auth_sessions.refresh_token` (as keel does today). Envelope encryption with a key from `get_secret_key` is not in this feature's scope.
- **Rationale**: The spec does not ask for it and US7 requires row-compatibility with keel. Flagged because the owner's stated preference is high-security defaults; a follow-up spec can add `danger_plaintext_refresh_tokens()` once encryption exists.

## R24. Crate for JWT and store adapters — **FLAGGED** naming
- **Decision**: Twelve crates, not nine: the request's list omitted `mbr-auth-jwt`, `mbr-auth-store-postgres` and `mbr-auth-store-sqlite`, but the spec names all three (US3, FR-009, FR-012–014, US7 AS1). They are kept as separate crates: `mbr-auth-jwt` has no OIDC client dependency and is what 011-mcp depends on; the store crates each pull a database driver. See plan.md Complexity Tracking.

## R25. Conformance macro names
- **Decision**: `provider_conformance!`, `session_store_conformance!` (covers `SessionStore` + `ChallengeStore` + `UserDirectory`, since one adapter type implements all three), `passkey_store_conformance!` (covers `PasskeyStore` + `RecoveryCodeStore`). The spec's `store_conformance!` is the `session_store_conformance!` macro; the longer name distinguishes it from the passkey suite.

## R26. Rate limiting of anonymous ceremony endpoints
- **Decision**: `POST /auth/passkeys/login/start`, `/login/finish` and `/auth/recovery` are documented as targets for 005's `RateLimitLayer`; `mbr-auth-axum` does not embed its own limiter. The quickstart shows the layer applied to the `/auth` router.
- **Rationale**: One rate-limiter implementation in the workspace (005 FR-019).
