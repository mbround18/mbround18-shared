# Quickstart: OIDC login + passkeys on an axum router

```rust
use std::sync::Arc;
use mbr_auth_axum::{AuthState, SessionUser, routes};
use mbr_auth_core::{MemoryAuthStore, SessionPolicy};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_config::env::Env;

#[tokio::main]
async fn main() -> Result<(), mbr_config::StartError> {
    let env = Env::real();
    let public_origin = env.required_url("PUBLIC_ORIGIN")?;                   // https://app.example.com
    let provider = OidcProvider::discover(OidcConfig::from_env(&env, "OIDC")?).await?; // OIDC_ISSUER, OIDC_CLIENT_ID, OIDC_CLIENT_SECRET(_FILE)
    let store = Arc::new(MemoryAuthStore::default());                         // swap: PgAuthStore::connect(&DatabaseConfig::from_env(&env)?).await?
    let auth = AuthState::builder(public_origin)
        .provider(provider)
        .store(store)                                                         // SessionStore + UserDirectory + ChallengeStore + PasskeyStore + RecoveryCodeStore
        .policy(SessionPolicy::default())                                     // 8h absolute, 30m idle, 10 sessions/user
        .passkeys(PasskeyConfig::from_env(&env)?)                             // PASSKEY_RP_ID defaults to the origin host
        .finish()?;
    let app = axum::Router::new()
        .route("/api/me", axum::routing::get(|SessionUser(s): SessionUser| async move { axum::Json(s.identity.clone()) }))
        .layer(auth.csrf_layer())                                             // 401/403 for unauthenticated or cross-site mutations
        .nest("/auth", routes(auth.clone()))                                  // /login /callback /logout /me /passkeys/* /recovery
        .with_state(auth);
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.map_err(mbr_config::StartError::dependency)?;
    axum::serve(listener, app).await.map_err(mbr_config::StartError::dependency)
}
```

Browser flow: `GET /auth/login?return_to=/dash` → IdP → `/auth/callback` sets `__Host-session` (Lax, HttpOnly) and `__Host-session-csrf`; SPAs send the CSRF cookie's value as `x-csrf-token` on mutations and read `/auth/me` for the identity. Passkeys: after first login, `POST /auth/passkeys/register/start|finish` (shows recovery codes once); later `POST /auth/passkeys/login/start|finish` signs in without the IdP. Tests: `mbr_auth_testkit::FakeProvider` replaces `OidcProvider`, `SoftAuthenticator` replaces the browser authenticator; see `contracts/testkit.md`.
