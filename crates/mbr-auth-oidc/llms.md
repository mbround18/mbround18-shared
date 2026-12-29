## Purpose
OpenID Connect `IdentityProvider` for `mbr-auth-core`: discovery (or manual endpoints), authorization-code + PKCE S256 + state + nonce, ID-token verification through `mbr-auth-jwt`, refresh (ID token or UserInfo), RP-initiated logout, over an `OriginLockedClient` that refuses any URL outside the issuer's origin and `OIDC_ALLOWED_ORIGINS` (1 MiB bodies, 10 s timeout). `OidcConfig::from_env` reads the `OIDC_*` table below; `ClaimsConfig` presets map Keycloak realm or client roles to owner/admin/user.

## When not to use
- Do not use for GitHub or Discord; they are OAuth 2.0 without ID tokens (`mbr-auth-oauth`).
- Do not use for bearer-token resource servers; verify access tokens with `mbr-auth-jwt` directly.
- Do not turn `origin_locked` off outside tests; a discovery document pointing at another host is then followed. For an issuer reached at an internal address, list that origin in `OIDC_ALLOWED_ORIGINS`.
- Do not pass `OIDC_CLIENT_SECRET` to a browser-only client; public clients omit it and rely on PKCE.

## Features
- `origin-locked` (default): `OidcConfig::origin_locked` defaults to `true`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `OIDC_ISSUER` | required | Issuer URL; discovery at `/.well-known/openid-configuration` |
| `OIDC_CLIENT_ID` | required | Client id |
| `OIDC_CLIENT_SECRET` (`_FILE`, `_BASE64`) | unset | Confidential client secret |
| `OIDC_REDIRECT_URL` | `<PUBLIC_ORIGIN>/auth/callback` | Registered callback |
| `OIDC_SCOPES` | `openid profile email` | Space- or comma-separated |
| `OIDC_CA_FILE` | unset | Extra PEM root for a private issuer |
| `OIDC_CLAIMS_PRESET` | `generic` | `generic` (`roles`), `keycloak` (`realm_access.roles`), `keycloak-client` (`resource_access[<client_id>].roles`) |
| `OIDC_ROLES_CLAIM` | preset | Dotted / indexed path to the roles claim |
| `OIDC_ROLE_OWNER`, `OIDC_ROLE_ADMIN`, `OIDC_ROLE_USER` | `owner`, `admin`, empty | Claim values per role; empty `USER` = every member is a user |
| `OIDC_ROLE_REQUIRED` | empty | Values at least one of which must be present, else 403 `not_a_member` |
| `OIDC_SILENT_REAUTH` | `true` | Try `prompt=none` when a session's refresh fails |
| `OIDC_ORIGIN_LOCKED` | feature default | Set `false` only in tests |
| `OIDC_ALLOWED_ORIGINS` | unset | Comma-separated further origins (`http://keycloak:8080`) the token, JWKS and userinfo endpoints may be on; exact, no wildcards. A listed `http` origin gets the client secret and tokens without TLS |
| `OIDC_LEEWAY_SECS` | `60` | Clock skew, capped at 300 |
| `OIDC_AUTHORIZATION_URL`, `OIDC_TOKEN_URL`, `OIDC_JWKS_URL`, `OIDC_END_SESSION_URL`, `OIDC_USERINFO_URL` | unset | Skip discovery; the first three together |

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_testkit::{Clock, SystemClock};
use url::Url;

async fn provider(lookup: &impl mbr_config::Lookup, public_origin: &Url) -> Result<OidcProvider, mbr_auth_oidc::OidcError> {
    let cfg = OidcConfig::from_env(lookup, public_origin)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    OidcProvider::discover(cfg, clock).await
}
// let auth = AuthState::builder(public_origin).provider(provider).store(store).finish()?;
```
Builder form: `OidcConfig::builder(issuer, "client").client_secret(secret).redirect_url(url).claims(ClaimsConfig::keycloak()).finish()?`; `.manual_endpoints(authorization, token, jwks)` skips discovery.

## Test adapter
`mbr_auth_testkit::wiremock_issuer::start(&fake)` (feature `wiremock`) serves discovery, JWKS, authorize, token, userinfo and logout for a `FakeProvider`; `provider_conformance!(oidc, factory)` runs the provider contract against it, `tests/forgery.rs` runs every `Forgery` through `OidcProvider::verifier()`. For route tests skip HTTP entirely and pass the `FakeProvider` itself as the provider.
