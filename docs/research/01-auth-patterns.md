# Auth patterns across the sibling Rust repos

Extracted 2026-11-05. Source material for the auth specs.

## 0. Inventory
| Repo | Auth found |
|---|---|
| fathom | `crates/web-auth` (OIDC, GitHub, Discord, sessions, CSRF, cookies), `crates/web-passkeys`; consumers keel/depths; second OIDC stack `src/backend/oidc`; k8s impersonation; HMAC webhooks (keel); XChaCha sealed master key |
| finops | `finops-auth` ports (identity, sessions, password, step-up, throttling); `finops-oidc` hand-written on jsonwebtoken w/ JWKS rotation + zeroize; Argon2id |
| slam-usa | `libs/oidc` on jsonwebtoken w/ strong JWKS cache + fake provider; gateway cookie-or-Bearer API key; opaque hashed session tokens; reads k8s SA token |
| nats-map | `natsmap-auth`: openidconnect 4 + tower-sessions custom store, implicit-principal Layer, Cedar policy, HMAC confirm tokens |
| viki | GitHub/Discord OAuth by hand; HS256 JWT session cookie (30d, no revocation); GitHub App RS256 JWT; webhook HMAC; opaque MCP tokens |
| audit-mcp | OAuth 2.1 resource server: JWT bearer vs JWKS, audience, scope, WWW-Authenticate resource metadata |
| gh-audit | GitHub App JWT → installation token cache (`gh-core`); knock-knock HMAC stateless cookie |
| valheim-muninn | Discord OAuth + axum-extra PrivateCookieJar; gRPC bearer gate with ct_eq |
| bopomofo | `accounts` ports IdentityProvider/SessionStore (Discord); hand cookie code; same-origin middleware |
| offroad | passkey-only admin (webauthn-rs), `__Host-` cookie, Strict |
| keycloak | `bna-apps-core` realm/client provisioning (WASM), no runtime auth |
| agent-secret-manager | capability-URL token, `Secret` newtype |

## 1. OIDC / OAuth
- openidconnect v4: fathom `web-auth/src/oidc.rs` (discover, ProviderMetadataWithLogout, PKCE S256, CsrfToken+Nonce, constant-time state, refresh transient/rejected, end_session_url, pure `map_identity` with dotted claim paths e.g. `realm_access.roles`); env `FATHOM_OIDC_ISSUER/_CLIENT_ID/_CLIENT_SECRET(_FILE)/_SCOPES/_CA_FILE`, https unless loopback. nats-map `natsmap-auth/src/oidc.rs` (client_secret_file via figment, manual-metadata plain-OAuth fallback, ExtraClaims groups_claim/policy_claims, LoginState in tower-session, routes /auth/login|callback|logout, principal `oidc:<issuer>#<sub>`).
- jsonwebtoken hand-written: finops `finops-oidc` (origin-locked hyper client, no redirects, size/time caps, Zeroizing secret, acr_values; port `IdentityProvider{authorization_url, exchange(code,pkce,nonce)->VerifiedIdentity}`); slam `libs/oidc` (explicit endpoints `OIDC_*_URL`, VerifiedIdentity w/o roles, silent prompt=none, `pkce.rs` RFC vector).
- Plain OAuth2: fathom github/discord adapters of shared trait; viki (UUID-based PKCE — weak); valheim `Discord` trait; bopomofo `IdentityProvider` port; knock-knock HMAC state.
- Most mature: fathom web-auth (browser flow, conformance suite); finops-oidc/slam for hardened verifier.

## 2. JWT
- Best JWKS cache: slam `libs/oidc/src/keys.rs` (refresh on unknown kid or SOFT_AGE=15m; FRUITLESS_FETCH_EVERY=60s only for misses; keep old keys on failure). `token.rs` asymmetric-only allowlist, ct nonce/azp.
- finops `token.rs:70`: Validation w/ leeway, nbf, iss, aud, required [exp,iss,aud,sub], key.alg==header.alg, azp==client_id.
- audit-mcp `src/http/auth.rs`: resource server; ALLOWED_ALGORITHMS RS/ES/PS; JWKS_TTL 300s; aud=resource URL; scope|scp; AuthError Missing/Invalid/Forbidden → 401/401/403; `challenge()` Bearer resource_metadata.
- GitHub App JWT (RS256, iat-60, exp+540, iss=app_id) written 4×: gh-audit gh-core (caches, auto-lookup), audit-mcp, viki, paws.
- Test signing: nats-map HS256, finops ring, slam fixed RSA testkeys, fathom rsa pem, audit-mcp inline PEM.

## 3. Sessions / cookies / CSRF
- Dominant: opaque server-side session, sha256 hash stored. fathom `session.rs` (absolute 8h, idle 30m, per-user caps, sweeper, Ended broadcast, SecretString, redacted Debug; keel persists to PG with authz_epoch). finops `SessionStore` trait (insert/find/save/remove/for_member/stale), `SessionToken(Zeroizing)`, step-up. slam identity `issue()`. bopomofo sliding expiry. knock-knock hash_token/new_token. viki mcp_token.
- Library: nats-map tower-sessions (Lax, secure flag, OnInactivity, backend Memory|Store port). valheim PrivateCookieJar encrypted JSON, invalidated on policy_hash change.
- Stateless: viki HS256 JWT; knock-knock HMAC `__Host-kk_session` 15m.
- Cookie attrs table: fathom `__Host-fathom_session` Lax Secure-unless-localhost; finops Strict session/Lax login; slam `slam_session` Lax /api; bopomofo `__Host-` in release; offroad Strict; viki no prefix.
- CSRF best: fathom `csrf.rs` check_mutation (Origin == configured, Sec-Fetch-Site absent|same-origin, ct x-csrf-token) + `safe_return_path`. Others origin-only; viki/nats-map rely on SameSite.
- Duplicate `cookie_value` iterator chain ×3 (fathom, slam gateway, bopomofo); Set-Cookie string builders ×5.

## 4. Axum extractors / middleware
- fathom `extract.rs`: `AuthState` via FromRef; `SessionUser(Arc<Session>)` FromRequestParts (reuses extension, else 401 `{"error":"unauthenticated","loginUrl"}`); `CsrfLayer` (safe methods pass; else session 401 + CSRF 403, inserts SessionUser). Cleanest reusable guard.
- nats-map `PrincipalLayer` → `CurrentPrincipal` ext (implicit or session); authz in GraphQL `guard.rs require(ctx, action, resource)` via Cedar w/ per-request cache; codes DENIED/UNAUTHENTICATED.
- slam gateway `require_session`: Credential::{Session, ApiKey}, Bearer wins, 502 when identity down; `Staff` extractor w/ capability checks.
- finops `Refusal{status, code}`; error map Rejected→401, Locked/NotAMember/StepUpRequired→403.
- offroad `Caller{perms}.can(Perm)` enum set + origin_guard.
- keel `RoleMapping{claim, owner, admin, user, required}` → InstanceRole; authz_epoch bump ends sessions.

## 5. Passwords, HMAC, API keys, k8s
- Argon2id only finops (`keys.rs:248`, KdfParams, HKDF → verifier + wrap key, ct_eq; policy min 12 chars).
- Passkeys: fathom `web-passkeys` crate (store trait, ceremonies, recovery codes); offroad webauthn-rs direct.
- HMAC webhooks best: keel `hooks.rs:204-235` (`verify_slice`, GitHub `x-hub-signature-256`, Forgejo/Gitea, generic `x-keel-signature`, previous-secret rotation window). viki hand ct compare + delivery dedupe. meilisearch `hmac_key` unused. No Discord Ed25519 anywhere.
- API keys: slam Bearer resolve; slam mcp BearerFromRequest; viki opaque; valheim husk-grpc Gate; agent-secret-manager capability token.
- k8s: slam `libs/kube` re-reads SA token per call; fathom `kubeauth.rs` TokenCell + Impersonate-User/Group tower Layer, fail closed, sensitive headers; meili `get_master_key` duplicated 3×.
- Constant-time compare hand-written 3× (slam, viki, valheim); fathom/finops use `subtle`.

## 6. Keycloak
- `bna-apps-core` pure/WASM: AppSetupRequest → SetupPlan (CreateClient, CreateClientRole, MapRoleToGroup, AddRolesClaimMapper); group-restricted sign-in via reserved access role + post-broker flow; `pulumi/apps.toml` lists keel/forgejo/ha; secrets `KEYCLOAK_<NAME>_CLIENT_SECRET`. Realm `boop-ninja` at auth.boop.ninja. fathom ships realm JSON.

## 7. Secrets
- secrecy 0.10 only fathom; zeroize only finops; hand `Secret(String)` newtype ×6 (audit-mcp, agent-secret-manager, valheim ×3, fathom oidc store). `*_FILE` convention fathom/finops/nats-map; plain env slam/viki/audit-mcp/paws/gh-audit; keel MasterKey 32-byte file mode 0400.

## 8. Tests
- wiremock OIDC issuer: nats-map `natsmap-auth/tests/oidc.rs`. In-process fake IdP: slam `libs/oidc/src/fake.rs` behind `test-support` (Claims builder, forgeries alg=none/wrong key/kid, rotate_keys, staged codes/errors) — best. fathom `web-auth/tests/common` `Driver` conformance suite over every IdentityProvider; `insecure-test-endpoints` feature. Port fakes: finops `testing.rs`, bopomofo `fakes.rs`, nats-map `fakes`.

## Recommended split (agent)
auth-core (Identity, IdentityProvider trait fathom-shape, PendingLogin, SessionStore + SessionPolicy, pkce, random_token/token_hash, ct_eq via subtle, re-export SecretString, map_identity/ClaimsConfig/RoleMapping, csrf) · auth-jwt (JwksCache slam algo, IdTokenVerifier, AccessTokenVerifier/resource-server) · auth-oidc (openidconnect provider + manual-endpoint mode + origin-locked client) · auth-oauth-providers (GitHub, Discord + guilds) · auth-axum (CookieConfig, cookie_value, AuthState/SessionUser/CsrfLayer, Credential resolver, PrincipalLayer, 401/403 bodies, login/callback/logout routes, tower-sessions adapter) · auth-store-{mem,postgres,sqlite} · auth-webhooks (HMAC multi-scheme + rotation) · github-app-auth (JWT minter + installation cache) · k8s-auth (SA token reader, TokenCell, impersonation layer, get_secret_key) · auth-testkit (FakeProvider, Driver conformance, wiremock helpers, test keys). Keep passkeys as fathom's crate; keycloak exports a claims preset.
Gaps to fix on migration: viki JWT/PKCE/CSRF; meili unused hmac_key; gh-audit plain String secrets; nats-map SameSite-only CSRF.
