## Purpose
Everything an axum service needs to log users in and tell who is calling: `AuthState` (provider + store + cookie/CSRF config + session sweeper), `routes(auth)` for `/login`, `/callback`, `/logout`, `/me` and the passkey/recovery routes, `__Host-` cookies with `SameSite=Lax` plus a `Strict` CSRF cookie, `CsrfLayer` (origin / `Sec-Fetch-Site` / `x-csrf-token` rules from `mbr-auth-core`), `PrincipalLayer` + `CurrentPrincipal` (session, API key or bearer, never rejecting), the extractors `SessionUser` / `ManagementUser` / `OptionalUser` / `Credential` / `BearerClaims` with `AuthRejection` problem bodies in the `mbr-errors` shape, `BearerLayer` for OAuth resource servers (RFC 6750 / 9728 challenges) and, behind features, `WebhookVerifyLayer` and a `tower-sessions` shim.

## When not to use
- Do not write login handlers or cookie parsing yourself; `routes(auth)` plus one layer stack is the whole surface, and the cookie names, flags and CSRF are the hardened part.
- Do not run it without a `PUBLIC_ORIGIN` that is `https://` outside loopback; `CookieConfig::from_public_origin` refuses an insecure origin.
- Do not use `MemoryAuthStore` (`.in_memory()`) behind more than one replica; pick `mbr-auth-store-postgres`, `-sqlite` or `-mongo`.
- Do not take `OptionalUser` where the route must be protected; it never rejects. Use `SessionUser` (full scope only) or `ManagementUser` (any scope).
- Do not protect a GraphQL or JSON API from a browser without `CsrfLayer`; the session cookie alone is not proof of intent.

## Features
| Feature | Default | Adds |
|---|---|---|
| `oidc` | yes | `mbr-auth-oidc` re-export for `OidcProvider` |
| `oauth-github`, `oauth-discord` | no | `mbr-auth-oauth` providers |
| `passkeys` | no | `/passkeys/*` and `/recovery*` routes, `AuthStateBuilder::{passkeys, passkey_store, store_with_passkeys}`; `/invitations/redeem` with `AuthStateBuilder::invitations(store)` |
| `providers` | no | `AuthStateBuilder::providers(LoadedProviders)` for `#[auth_providers]` declarations; enables passkeys (defaults) when declared |
| `macros` | no | `#[require_role]`, `#[require_group]`, `#[require_any]`, `#[require_all]` (plus the startup audit); `Guard<R>` and `RequireLayer` need no feature |
| `postgres`, `sqlite` | no | `mbr_auth_axum::store::{postgres, sqlite}` re-exports |
| `mongo` | no | `mbr_auth_axum::store::mongo` re-export (`MongoAuthStore`: sessions, users, challenges; passkeys not yet) |
| `tower-sessions` | no | `SessionStoreAdapter<S>`: `tower_sessions::SessionStore` over a core store |
| `webhooks` | no | `WebhookVerifyLayer`, `WebhookVerifyService`, `VerifiedWebhook` |
| `otel` | no | OpenTelemetry counters `mbr_auth.logins`, `mbr_auth.guard.denials`, `mbr_auth.approvals` (labels: provider, outcome, rule, mode only) |

## Environment
None read by the crate; the service composes `PUBLIC_ORIGIN`, `OIDC_*` / `GITHUB_*` / `DISCORD_*`, `PASSKEY_*`, `DATABASE_URL` and `BEARER_*` as `apps/example-service/src/auth.rs` does.

## Wiring example
```rust
use axum::{Router, routing::get};
use mbr_auth_axum::{AuthState, CurrentPrincipal, RoutePaths, SessionUser, routes};
use mbr_auth_core::IdentityProvider;
use mbr_auth_store_postgres::PgAuthStore;
use url::Url;

async fn whoami(SessionUser(session): SessionUser) -> String {
    format!("{} ({:?})", session.user_id, session.identity.roles)
}

fn app(origin: Url, provider: impl IdentityProvider, store: PgAuthStore) -> Result<Router, mbr_auth_core::AuthError> {
    let auth = AuthState::builder(origin)
        .provider(provider)
        .store_with_passkeys(store)             // or .store(..) / .in_memory()
        .routes(RoutePaths::new("/auth").post_logout_redirect("/"))
        .finish()?;                             // starts the sweeper inside a runtime
    Ok(Router::new()
        .route("/api/whoami", get(whoami))
        .layer(auth.csrf_layer())               // mutations need Origin/Sec-Fetch-Site or x-csrf-token
        .layer(auth.principal_layer())          // CurrentPrincipal on every request
        .nest("/auth", routes(auth)))
}
```

| Route | Behaviour |
|---|---|
| `GET /auth/login?return_to=/path` | 303 to the IdP (PKCE, state, nonce); same-origin `return_to` only |
| `GET /auth/callback` | exchanges the code, issues a session, sets cookies, 303 to `return_to`; IdP errors → 403 `login_denied` / `not_a_member` |
| `POST /auth/logout` | CSRF-checked; ends the session, clears cookies, 303 to `post_logout_redirect` or the IdP end-session URL |
| `GET /auth/me` | `{identity, userId, provider, scope, csrfToken, createdAt, expiresAt, idleExpiresAt}`; `Cache-Control: no-store` |
| `POST /auth/passkeys/{register,login}/{start,finish}`, `GET /auth/passkeys`, `PATCH\|DELETE /auth/passkeys/{id}`, `POST /auth/recovery[/regenerate]`, `POST /auth/invitations/redeem` | feature `passkeys`; sign-in routes are anonymous and rate-limited by the service |

| Extractor | Rejects with |
|---|---|
| `SessionUser(Arc<Session>)` | 401 `unauthenticated` `{code, message, loginUrl}` (cookie cleared); 403 `insufficient_scope` for a credential-management session |
| `ManagementUser` | 401 `unauthenticated` only |
| `OptionalUser(Option<..>)` | never |
| `Credential` | bearer API key via `ApiKeyResolver` or session; 401 without `loginUrl` for an unknown key |
| `BearerClaims(Arc<AccessClaims>)` | 401 `invalid_token` / 403 `insufficient_scope` with `WWW-Authenticate: Bearer …` |

Operator procedures (`auth.sessions.end_all`, `auth.bump_authz_epoch`) are in the README; `auth.subscribe()` streams `SessionEvent`s.

## Test adapter
`AuthState::builder(origin).provider(FakeProvider::new(issuer, clock)).in_memory().finish()` with `mbr_auth_testkit::SessionJar` (feature `http`) drives the full login → `/auth/me` → logout flow against a `Router` without a socket (`tests/login_flow.rs`, `tests/keel_parity.rs`). `FakeClock` advances idle and absolute expiry; `capture_spans` asserts the `auth.login` / `auth.session_ended` events. `SoftAuthenticator` (feature `passkeys`) answers the WebAuthn ceremonies in-process.
