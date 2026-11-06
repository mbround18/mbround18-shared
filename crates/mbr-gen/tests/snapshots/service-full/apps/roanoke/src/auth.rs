//! Login (OIDC) with in-memory sessions. Runtime-optional: on only when `OIDC_ISSUER` is set,
//! which then requires `PUBLIC_ORIGIN`. For more than one replica, move sessions to a shared
//! store (`mbr-auth-store-postgres`).

use std::sync::Arc;

use axum::Router;
use mbr_auth_axum::{AuthState, RoutePaths, routes};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_config::{Lookup as _, ProcessEnv, StartError};
use url::Url;

/// The public origin of this service, e.g. `https://app.example.com`.
pub(crate) const PUBLIC_ORIGIN: &str = "PUBLIC_ORIGIN";

/// The auth state when `OIDC_ISSUER` is set, else `None`.
///
/// # Errors
///
/// [`StartError::Other`] for a missing or bad `PUBLIC_ORIGIN` / `OIDC_*` value;
/// [`StartError::Dependency`] when OIDC discovery fails.
pub(crate) async fn from_env() -> Result<Option<AuthState>, StartError> {
    let env = ProcessEnv;
    if env.get("OIDC_ISSUER").is_none_or(|v| v.is_empty()) {
        return Ok(None);
    }
    let raw = env.get(PUBLIC_ORIGIN).unwrap_or_default();
    let origin = Url::parse(&raw).map_err(StartError::other)?;
    let cfg = OidcConfig::from_env(&env, &origin).map_err(StartError::other)?;
    let provider = OidcProvider::discover(cfg, Arc::new(mbr_testkit::SystemClock))
        .await
        .map_err(|e| StartError::dependency("oidc discovery", e))?;
    AuthState::builder(origin)
        .provider(provider)
        .in_memory()
        .routes(RoutePaths::new("/auth"))
        .finish()
        .map(Some)
        .map_err(StartError::other)
}

/// `api` behind CSRF checks and the principal layer, plus `/auth/*`.
pub(crate) fn wrap(api: Router, auth: &AuthState) -> Router {
    api.layer(auth.csrf_layer())
        .layer(auth.principal_layer())
        .nest("/auth", routes(auth.clone()))
}
