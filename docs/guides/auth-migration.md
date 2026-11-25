# Migrating an existing service to `mbr-auth-*`

This guide walks each repository that grew its own login code through the swap to the shared crates ([spec 006](../../specs/006-auth/spec.md), user story 7). Read [`auth.md`](auth.md) first for the wiring; this page only covers what differs from a green-field adoption.

Common ground for every repo:

1. Pin the crates to a tag (see [`adopting-a-crate.md`](adopting-a-crate.md)).
2. Replace the hand-written `/auth/*` routes with `mbr_auth_axum::routes(auth)` and the session middleware with `CsrfLayer` + the `SessionUser` / `ManagementUser` / `OptionalUser` extractors.
3. Rename environment variables (tables below). `OIDC_*`, `GITHUB_*`, `DISCORD_*`, `PUBLIC_ORIGIN`, `DATABASE_URL` and `PASSKEY_*` are read by `OidcConfig::from_env`, the OAuth adapters, `AuthState::builder` and `PasskeyConfig`; see the [`config` guide](config.md) for prefixing.
4. Ship behind a feature flag or a canary: sessions issued by the old code and the new code can coexist only for fathom (below); everywhere else users log in once more.
5. Delete the old module and its tests; keep the e2e login spec and point it at `/auth/me`.

## Upgrading to declared providers, guards and approval (016)

This applies to services already on `mbr-auth-*`. Everything here is opt-in except the first point. The new API is in [`auth-providers.md`](auth-providers.md).

- **Breaking struct literals.** `Identity` gains `memberships: Memberships` and `ClaimsConfig` gains `memberships: MembershipMapping`. Code that builds either type with a struct literal must add the field, or end the literal with `..Default::default()`. Serialized sessions are unaffected: both fields default when missing, so 006 sessions load unchanged and nobody has to sign in again.
- **Coarse roles are unchanged.** `owner`, `admin` and `user` are still mapped by `RoleMapping`, so `ManagementUser` behaves as before. Memberships are added alongside.
- **One provider: no change.** `/auth/login` and `/auth/callback` keep working.
- **More than one provider:** each provider gets `/auth/<id>/login` and `/auth/<id>/callback`. Bare `/auth/login` returns 400 `provider_required`. Register the new callback URLs with each identity provider, or set `<ID>_REDIRECT_URL`. A session's `provider` field is now the registry id.
- **Hand-built providers → declaration.** Replace a chain of `.provider(..)` calls and per-provider `from_env` calls with one `#[auth_providers(..)]` struct plus `.providers(Auth::from_env(&origin).await?)`. Environment variable names follow the provider id, so `oidc(name = "oidc")` keeps reading `OIDC_*`.
- **Hand-written role checks → guards.** Replace `if !user.roles.contains(..) { return 403 }` with `#[require_role(..)]` or `#[require_group(..)]`. The denial codes are `insufficient_role` and `insufficient_group`; update any client that matched on the old code.
- **Bearer services.** Set `.bearer_memberships(MembershipMapping::keycloak())` so that guards see roles from access tokens.

## fathom (`apps/keel`, `apps/depths`, `crates/web-auth`)

keel is the reference implementation most of the shared design came from, so the migration is a schema copy plus renames. Cookies keep resolving across the deploy.

**Sessions.** Run the compatibility migration once, after the embedded migrations have created the `auth_*` tables and before the new binary takes traffic:

```rust
let store = PgAuthStore::connect(&cfg).await?;   // runs ./migrations
store.migrate_from_fathom_keel().await?;         // copies users + sessions, idempotent
```

The SQL is `crates/mbr-auth-store-postgres/migrations/compat/fathom_keel_to_mbr.sql` (also exported as `FATHOM_KEEL_COMPAT_SQL`); it is `INSERT … ON CONFLICT DO NOTHING`, so it may run on every start during the transition. The pool's role needs `SELECT` on keel's `users` and `sessions`. What it does:

| keel | mbr | note |
|---|---|---|
| `users.issuer`, `users.subject` | `auth_users.user_id = issuer || '#' || subject` | `UserId` |
| `users.instance_role` | `identity.roles`: `owner` → `["owner","user"]`, `admin` → `["admin","user"]`, `user` → `["user"]` | `Identity::primary_role()` is the old `instance_role` |
| `users.authz_epoch` | `auth_user_epochs.authz_epoch` | copied as-is |
| `sessions.id` (hex sha256 of the cookie) | `auth_sessions.token_hash` | same hash, so the same cookie resolves |
| `sessions.last_seen_at` | `last_seen`; `idle_expires_at = now() + 30 min` | keel had no idle timeout: every migrated session gets one window from the migration |
| `sessions.authz_epoch` | `auth_sessions.authz_epoch` | stale sessions stay stale and are ended on first use (`EpochBumped`) |
| `users.disabled_at IS NOT NULL` | user copied, sessions not | passkeys and recovery codes still attach; the user cannot log in until re-enabled through the IdP |
| `sessions.expires_at <= now()` | not copied | |
| `sessions.recovering`, `verified_at` | dropped | the shared model has `scope = credential_management` instead |
| `passkeys`, `api_tokens`, `audit_log` | untouched | keel's own tables; drop `sessions` when the old binary is gone |

Verified by `crates/mbr-auth-store-postgres/tests/keel_compat.rs` (needs Docker: `cargo test -p mbr-auth-store-postgres --features integration`).

**Cookies.** `CookieConfig::from_public_origin("fathom_session", &public_origin)` yields `__Host-fathom_session` and `__Host-fathom_session-csrf`; Depths uses `"depths_session"`. The login cookie (`__Host-fathom_login`) is replaced by the challenge store and does not need to survive the deploy. The CSRF token is derived from the session hash, so a browser holding an old session cookie gets its CSRF cookie back on the first `/auth/me` call.

**Role mapping.** keel's `RoleMapping { claim, owner, admin, user, required: bool }` becomes `ClaimsConfig::keycloak()` with the same value lists; `required: true` is `cfg.roles = cfg.roles.require_mapped()`, which refuses tokens that match none of the three lists with 403 `not_a_member`. Two small differences:

- keel keeps one `InstanceRole`; we keep a set and `Identity::primary_role()` returns the most privileged one. `user` is held only when a `user` value matched (or when the `user` list is empty), so an owner token without `fathom-user` is `["owner"]`; the compat migration grants `user` to every copied owner and admin because keel treated them as members.
- With `required: false` keel gives unmatched members `user`. We do the same only when `user` is left empty (the default); an explicit `user` list makes unmatched members role-less (still admitted by `SessionUser`).

Behaviour parity (`crates/mbr-auth-axum/tests/keel_parity.rs`, `ClaimsConfig::keycloak()` against keycloak-shaped claims, `ROLE_REQUIRED=true`):

| `realm_access.roles` | keel `instance_role` | `/auth/me` `identity.roles` |
|---|---|---|
| `fathom-owner, fathom-user, offline_access` | `owner` | `["owner","user"]` |
| `fathom-admin, fathom-user` | `admin` | `["admin","user"]` |
| `fathom-user` | `user` | `["user"]` |
| `fathom-admin, fathom-owner` | `owner` | `["owner","admin"]` |
| `offline_access` | refused (`NotMapped`) | 403 `not_a_member` |

**CSRF.** `check_mutation` against `web-auth/src/csrf.rs`, row for row (`crates/mbr-auth-core/tests/csrf_table.rs`, `fathom_check_mutation_parity`):

| Origin | Sec-Fetch-Site | token | fathom | mbr (`require_token(true)`) |
|---|---|---|---|---|
| match | `same-origin` | ok | accept | accept |
| match | absent | ok | accept | accept |
| match | `cross-site` / `same-site` | ok | reject | reject |
| mismatch (host, scheme, `null`) | any | ok | reject | reject |
| match | absent | wrong / absent | reject | reject |
| absent | absent | absent | reject | reject |
| **absent** | absent | ok | reject | **accept**: non-browser clients hold a session and the token; no Origin means no browser to protect |
| match | **`none`** | ok | reject | **accept**: a user-typed navigation cannot carry a forged Origin |

If fathom wants the stricter rows back, reject `Sec-Fetch-Site: none` and a missing Origin in a tower layer in front of `CsrfLayer`; the shared crate does not add a knob for it.

**Environment.**

| keel | mbr |
|---|---|
| `KEEL_PUBLIC_URL` | `PUBLIC_ORIGIN` |
| `KEEL_OIDC_ISSUER` | `OIDC_ISSUER` |
| `KEEL_OIDC_CLIENT_ID` / `_CLIENT_SECRET` | `OIDC_CLIENT_ID` / `OIDC_CLIENT_SECRET` |
| `KEEL_OIDC_SCOPES` | `OIDC_SCOPES` |
| `KEEL_OIDC_ROLE_CLAIM` | `OIDC_ROLES_CLAIM` (or `OIDC_CLAIMS_PRESET=keycloak`) |
| `KEEL_OIDC_OWNER_VALUES` / `_ADMIN_VALUES` / `_USER_VALUES` | `OIDC_ROLE_OWNER` / `OIDC_ROLE_ADMIN` / `OIDC_ROLE_USER` |
| `KEEL_OIDC_ROLE_REQUIRED` | `OIDC_ROLE_REQUIRED` |
| `KEEL_GITHUB_CLIENT_ID` / `_SECRET`, `FATHOM_GITHUB_CLIENT_ID` | `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` |
| `KEEL_DISCORD_CLIENT_ID` / `_SECRET` | `DISCORD_CLIENT_ID` / `DISCORD_CLIENT_SECRET` |

**web-auth user key.** `web-auth` keys per-user state by `hex(sha256(iss|sub))[..16]`; the shared `UserId` is `issuer#subject`. Any table keyed by the old hash (Depths favourites, keel audit rows) needs a one-off `UPDATE` joining through `users`.

## nats-map (`crates/natsmap-auth`)

- `implicit.rs` / `principal.rs` → `mbr_auth_axum::PrincipalLayer` and `CurrentPrincipal`. The implicit "first request creates a user" path is `OptionalUser` plus an explicit `/auth/login`.
- `session.rs` → `SessionStoreAdapter` (feature `tower-sessions` of `mbr-auth-axum`) if the tower-sessions layer stays, otherwise the native `SessionUser` extractor and drop tower-sessions.
- `oidc.rs` → `mbr_auth_oidc::OidcProvider::from_env(lookup, public_origin)`.
- CSRF: the SameSite cookie was the only protection; `CsrfLayer` adds Origin and token checks. Add `X-CSRF-Token` to the fetch wrapper in the web app (`@mbround18/auth-client` does it).
- Env: `OIDC_*` as above; `PUBLIC_ORIGIN` is new and required.

## slam-usa (`libs/oidc`, rauthy)

- `libs/oidc` (JWKS fetch + `jsonwebtoken` validation) → `mbr_auth_jwt::{JwksCache, AccessTokenVerifier}`; routes that take either a cookie or a bearer token use the `Credential` extractor, bearer-only APIs use `BearerLayer`.
- Env: `OIDC_ISSUER_URL` → `OIDC_ISSUER`; `OIDC_JWKS_URL` → `BEARER_JWKS_URL` (optional, discovered from the issuer when absent); `OIDC_CLIENT_ID` stays.
- rauthy puts roles in `roles` at the top level: `ClaimsConfig::generic()`.

## audit-mcp (`src/authz.rs`, `src/http/auth.rs`)

- Replace the hand-rolled bearer check with `BearerLayer::new(AccessTokenVerifier::new(AccessTokenConfig::new(issuer, resource).required_scopes([scope]), jwks, clock)?)`; it answers RFC 6750/9728 challenges with `resource_metadata`.
- Env: `AUDIT_OAUTH_ISSUER` → `OIDC_ISSUER`; `AUDIT_OAUTH_JWKS_URL` → `BEARER_JWKS_URL`; `AUDIT_OAUTH_REQUIRED_SCOPE` → `BEARER_REQUIRED_SCOPES`.
- GitHub App auth (`GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`) → `mbr_github_app::{AppConfig, InstallationTokens}`; the key becomes a `SecretBox`.

## viki (`crates/auth`, `apps/api/src/routes/{auth,webhook}.rs`)

Gaps listed in the research doc, in order of risk:

- The HS256 cookie JWT becomes an opaque session token (`SessionManager`); the JWT secret goes away.
- The UUID-derived PKCE verifier is replaced by `mbr_auth_core::Pkce` (43 to 128 chars from the OS CSPRNG) inside `OidcProvider`.
- There was no CSRF check; `CsrfLayer` adds one. Add the `X-CSRF-Token` header to the frontend fetch wrapper.
- `mcp_token.rs` (per-user MCP tokens) → `ApiKeyResolver` registered with `AuthState::builder(..).api_keys(..)`, consumed by `Credential`.
- `routes/webhook.rs` → `WebhookVerifyLayer::new(Scheme::GitHubSha256, Secrets::new(secret)).dedupe(MemoryDedupe::new())`. `GITHUB_WEBHOOK_SECRET` → `GITHUB_WEBHOOK_SECRET` (unchanged); `GITHUB_WEBHOOK_DEDUPE_TTL_SECS` is replaced by `MemoryDedupe::with_ttl`.
- `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY` (`_BASE64`) → `mbr-github-app`; base64 decoding happens in the loader, the crate takes PEM.
- `DISCORD_CLIENT_ID` stays; add `DISCORD_CLIENT_SECRET`.

## gh-audit (`crates/gh-core/src/client.rs`)

- The JWT minting and installation-token cache in `client.rs` → `mbr_github_app::InstallationTokens` (single-flight per installation, refreshed before expiry).
- Env: `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`, `GITHUB_APP_CLIENT_ID` keep their names; `GITHUB_APP_INSTALLATION_ID` is optional.
- The private key is a `secrecy::SecretBox<[u8]>`; never log it, never pass it through `format!`.

## meilisearch-operator (`crates/meili-shared/src/webhook.rs`)

- `hmac_key` verification → `mbr_auth_webhooks::verify(Scheme::GenericHeader("X-Meili-Signature"), ..)` if the webhook stays, otherwise delete the module; the operator does not need sessions.

## valheim-muninn, bopomofo (Discord)

- valheim-muninn is C#; no Rust auth to migrate. Its web companion, if any, follows the TypeScript package.
- bopomofo `apps/server/src/{auth,cookies,discord}.rs` and `crates/accounts/src/{oauth,session}.rs` → `mbr_auth_oauth::Discord` provider (`DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, optional `DISCORD_GUILD_ID` + `DISCORD_GUILD_ROLES`) with `SqliteAuthStore` or `PgAuthStore`. `accounts::session` is replaced wholesale; cookie names via `CookieConfig::from_public_origin("bopomofo_session", ..)`.

## finops (`crates/finops-api/src/http/auth.rs`)

- Bearer-only service: `BearerLayer`. Same env renames as audit-mcp.
