//! Login for the example service.
//!
//! `mbr-auth-oidc` is the browser provider and/or `mbr-auth-passkeys` handles passkeys;
//! `mbr-auth-axum` adds cookies, CSRF and the `/auth/*` routes over the in-memory store (swap
//! for Postgres in a real service).
//!
//! Auth is optional: with neither `OIDC_ISSUER` nor `PASSKEYS_ENABLED` in the environment the
//! service runs without it. Passkeys alone make a passkey-only deployment.

use std::sync::Arc;

use axum::http::request::Parts;
use axum::routing::get;
use axum::{Json, Router};
use mbr_auth_axum::{AuthState, CsrfLayer, SessionUser, routes};
use mbr_auth_core::{AuthError, IdentityProvider, MemoryAuthStore};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_config::{Lookup, StartError};
use mbr_server_layers::{IpKey, Key, KeyExtractor, RateLimitConfig, RateLimitLayer};
use mbr_testkit::SystemClock;
use url::Url;

/// Environment variable naming the browser-facing origin (`https://app.example`); required when
/// login is on.
pub const PUBLIC_ORIGIN: &str = "PUBLIC_ORIGIN";

/// Environment variable (`1`/`true`) turning passkey registration and sign-in on.
pub const PASSKEYS_ENABLED: &str = "PASSKEYS_ENABLED";

/// Anonymous sign-in attempts allowed per client IP: sustained per second and burst.
///
/// Only `/auth/passkeys/login/start` and `/auth/recovery` are keyed (see [`SignInKey`]); every
/// other route passes the layer unlimited. The layer sits inside the hardening layers, so a
/// trusted proxy's `ConnectInfo` is already resolved when it runs.
pub const SIGN_IN_RATE: RateLimitConfig = RateLimitConfig::new(1.0, 10);

/// Build the auth state from `OIDC_*`, `PASSKEY*` and [`PUBLIC_ORIGIN`]; `None` when neither
/// `OIDC_ISSUER` nor [`PASSKEYS_ENABLED`] is set.
///
/// # Errors
/// [`StartError::Other`] for a bad `OIDC_*`/`PASSKEY_*`/`PUBLIC_ORIGIN` value;
/// [`StartError::Dependency`] when discovery against the issuer fails.
pub async fn from_env(lookup: &impl Lookup) -> Result<Option<AuthState>, StartError> {
    let oidc = lookup.get("OIDC_ISSUER").is_some();
    let passkeys = lookup.get(PASSKEYS_ENABLED).is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    });
    if !oidc && !passkeys {
        return Ok(None);
    }
    let origin = lookup
        .get(PUBLIC_ORIGIN)
        .ok_or_else(|| {
            AuthError::Config(format!(
                "{PUBLIC_ORIGIN} is required with OIDC_ISSUER or {PASSKEYS_ENABLED}"
            ))
        })
        .and_then(|raw| {
            Url::parse(&raw).map_err(|e| AuthError::Config(format!("{PUBLIC_ORIGIN}: {e}")))
        })
        .map_err(StartError::other)?;
    let passkeys = passkeys
        .then(|| PasskeyConfig::from_env(lookup, &origin))
        .transpose()
        .map_err(StartError::other)?;
    let provider = if oidc {
        let cfg = OidcConfig::from_env(lookup, &origin).map_err(StartError::other)?;
        let issuer = cfg.issuer.to_string();
        Some(
            OidcProvider::discover(cfg, Arc::new(SystemClock))
                .await
                .map_err(|e| StartError::dependency(format!("OIDC issuer {issuer}"), e))?,
        )
    } else {
        None
    };
    state(provider, passkeys, origin)
        .map(Some)
        .map_err(StartError::other)
}

/// The auth state for `provider` and/or `passkeys`, backed by the in-memory store.
///
/// # Errors
/// [`AuthError::Config`] when both are `None` or `public_origin` is plain `http` off loopback.
pub fn state(
    provider: Option<impl IdentityProvider>,
    passkeys: Option<PasskeyConfig>,
    public_origin: Url,
) -> Result<AuthState, AuthError> {
    let mut builder = AuthState::builder(public_origin).store_with_passkeys(MemoryAuthStore::new());
    if let Some(provider) = provider {
        builder = builder.provider(provider);
    }
    if let Some(passkeys) = passkeys {
        builder = builder.passkeys(passkeys);
    }
    builder.finish()
}

/// Keys the sign-in rate limit by client IP, but only on the two anonymous sign-in routes;
/// everything else returns `None` and passes unlimited.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignInKey;

impl KeyExtractor for SignInKey {
    fn key(&self, parts: &Parts) -> Option<Key> {
        matches!(
            parts.uri.path(),
            "/auth/passkeys/login/start" | "/auth/recovery"
        )
        .then(|| IpKey.key(parts))
        .flatten()
    }
}

/// `/api/me` for the signed-in user, `/auth/*` for login, the CSRF layer over everything and
/// the sign-in rate limit outside it. Apply the result inside `Hardening::apply` so the
/// hardening layers run first.
pub fn with_auth(api: Router, auth: &AuthState) -> Router {
    let protected = Router::new()
        .route("/api/me", get(me))
        .with_state(auth.clone());
    api.merge(protected)
        .nest("/auth", routes(auth.clone()))
        .layer(CsrfLayer::new(auth.clone()))
        .layer(RateLimitLayer::new(SIGN_IN_RATE).with_key(SignInKey))
}

async fn me(SessionUser(session): SessionUser) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "userId": session.user_id,
        "email": session.identity.email,
        "displayName": session.identity.display_name,
        "roles": session.identity.roles,
    }))
}
