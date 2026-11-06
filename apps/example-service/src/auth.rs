//! Login for the example service: `mbr-auth-oidc` as the provider, `mbr-auth-axum` for cookies,
//! CSRF and the `/auth/*` routes, and the in-memory store (swap for Postgres in a real service).
//!
//! Auth is optional: with no `OIDC_ISSUER` in the environment the service runs without it.

use std::sync::Arc;

use axum::routing::get;
use axum::{Json, Router};
use mbr_auth_axum::{AuthState, CsrfLayer, SessionUser, routes};
use mbr_auth_core::{AuthError, IdentityProvider, MemoryAuthStore};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_config::{Lookup, StartError};
use mbr_testkit::SystemClock;
use url::Url;

/// Environment variable naming the browser-facing origin (`https://app.example`); required when
/// `OIDC_ISSUER` is set.
pub const PUBLIC_ORIGIN: &str = "PUBLIC_ORIGIN";

/// Build the auth state from `OIDC_*` and [`PUBLIC_ORIGIN`]; `None` when `OIDC_ISSUER` is unset.
///
/// # Errors
/// [`StartError::Other`] for a bad `OIDC_*`/`PUBLIC_ORIGIN` value;
/// [`StartError::Dependency`] when discovery against the issuer fails.
pub async fn from_env(lookup: &impl Lookup) -> Result<Option<AuthState>, StartError> {
    if lookup.get("OIDC_ISSUER").is_none() {
        return Ok(None);
    }
    let origin = lookup
        .get(PUBLIC_ORIGIN)
        .ok_or_else(|| AuthError::Config(format!("{PUBLIC_ORIGIN} is required with OIDC_ISSUER")))
        .and_then(|raw| {
            Url::parse(&raw).map_err(|e| AuthError::Config(format!("{PUBLIC_ORIGIN}: {e}")))
        })
        .map_err(StartError::other)?;
    let cfg = OidcConfig::from_env(lookup, &origin).map_err(StartError::other)?;
    let issuer = cfg.issuer.to_string();
    let provider = OidcProvider::discover(cfg, Arc::new(SystemClock))
        .await
        .map_err(|e| StartError::dependency(format!("OIDC issuer {issuer}"), e))?;
    state(provider, origin).map(Some).map_err(StartError::other)
}

/// The auth state for `provider`, backed by the in-memory store.
///
/// # Errors
/// [`AuthError::Config`] when `public_origin` is plain `http` off loopback.
pub fn state(provider: impl IdentityProvider, public_origin: Url) -> Result<AuthState, AuthError> {
    AuthState::builder(public_origin)
        .provider(provider)
        .store(MemoryAuthStore::new())
        .finish()
}

/// `/api/me` for the signed-in user, `/auth/*` for login, and the CSRF layer over everything.
/// Apply the result inside `Hardening::apply` so the hardening layers run first.
pub fn with_auth(api: Router, auth: &AuthState) -> Router {
    let protected = Router::new()
        .route("/api/me", get(me))
        .with_state(auth.clone());
    api.merge(protected)
        .nest("/auth", routes(auth.clone()))
        .layer(CsrfLayer::new(auth.clone()))
}

async fn me(SessionUser(session): SessionUser) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "userId": session.user_id,
        "email": session.identity.email,
        "displayName": session.identity.display_name,
        "roles": session.identity.roles,
    }))
}
