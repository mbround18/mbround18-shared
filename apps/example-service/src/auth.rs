//! Login for the example service.
//!
//! `mbr-auth-oidc` is the browser provider and/or `mbr-auth-passkeys` handles passkeys;
//! `mbr-auth-axum` adds cookies, CSRF and the `/auth/*` routes over the store [`AuthStore`]
//! picks from `DATABASE_URL`: Postgres, SQLite, or memory when unset.
//!
//! Auth is optional: with neither `OIDC_ISSUER` nor `PASSKEYS_ENABLED` in the environment the
//! service runs without it. Passkeys alone make a passkey-only deployment.

use std::sync::Arc;

use axum::http::request::Parts;
use axum::routing::get;
use axum::{Json, Router};
use mbr_auth_axum::store::{PgAuthStore, SqliteAuthStore};
use mbr_auth_axum::{AuthState, AuthStateBuilder, CsrfLayer, SessionUser, routes};
use mbr_auth_core::{AuthError, IdentityProvider, MemoryAuthStore};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_config::types::DatabaseConfig;
use mbr_config::{Lookup, StartError};
use mbr_health::{HealthCheck, Status};
use mbr_server_layers::{IpKey, Key, KeyExtractor, RateLimitConfig, RateLimitLayer};
use mbr_testkit::SystemClock;
use secrecy::ExposeSecret as _;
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

/// The store behind [`AuthState`], chosen from `DATABASE_URL` by [`AuthStore::connect`].
///
/// `Clone` shares the pool (or the in-memory data), so one copy goes into the builder and
/// another into the health registry.
#[derive(Clone, Debug)]
pub enum AuthStore {
    /// No `DATABASE_URL`: sessions live in this process and vanish on restart.
    Memory(MemoryAuthStore),
    /// `postgres://` / `postgresql://`.
    Postgres(PgAuthStore),
    /// `sqlite://path` or `sqlite::memory:`.
    Sqlite(SqliteAuthStore),
}

impl AuthStore {
    /// Connect (and migrate) the store named by `database`; memory when `None`.
    ///
    /// # Errors
    /// [`StartError::Other`] for a URL scheme that is not Postgres or SQLite;
    /// [`StartError::Dependency`] when connecting or migrating fails.
    pub async fn connect(database: Option<&DatabaseConfig>) -> Result<Self, StartError> {
        let Some(cfg) = database else {
            return Ok(Self::Memory(MemoryAuthStore::new()));
        };
        let scheme = cfg
            .url
            .expose_secret()
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase());
        match scheme.as_deref() {
            Some("postgres" | "postgresql") => PgAuthStore::connect(cfg)
                .await
                .map(Self::Postgres)
                .map_err(|e| StartError::dependency("auth store (postgres)", e)),
            Some("sqlite") => SqliteAuthStore::connect(cfg)
                .await
                .map(Self::Sqlite)
                .map_err(|e| StartError::dependency("auth store (sqlite)", e)),
            _ => Err(StartError::other(AuthError::Config(
                "DATABASE_URL must start with postgres://, postgresql:// or sqlite:".to_owned(),
            ))),
        }
    }

    /// `memory`, `postgres` or `sqlite`, for the startup banner.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Memory(_) => "memory",
            Self::Postgres(_) => "postgres",
            Self::Sqlite(_) => "sqlite",
        }
    }

    fn into_builder(self, builder: AuthStateBuilder) -> AuthStateBuilder {
        match self {
            Self::Memory(s) => builder.store_with_passkeys(s),
            Self::Postgres(s) => builder.store_with_passkeys(s),
            Self::Sqlite(s) => builder.store_with_passkeys(s),
        }
    }
}

impl HealthCheck for AuthStore {
    fn name(&self) -> &'static str {
        "auth-store"
    }

    async fn check(&self) -> Status {
        match self {
            Self::Memory(_) => Status::Up,
            Self::Postgres(s) => s.check().await,
            Self::Sqlite(s) => s.check().await,
        }
    }
}

/// Build the auth state from `OIDC_*`, `PASSKEY*` and [`PUBLIC_ORIGIN`] over the store for
/// `database`; `None` when neither `OIDC_ISSUER` nor [`PASSKEYS_ENABLED`] is set (no store is
/// opened then either).
///
/// # Errors
/// [`StartError::Other`] for a bad `OIDC_*`/`PASSKEY_*`/`PUBLIC_ORIGIN` value or database scheme;
/// [`StartError::Dependency`] when discovery against the issuer or the store connection fails.
pub async fn from_env(
    lookup: &impl Lookup,
    database: Option<&DatabaseConfig>,
) -> Result<Option<(AuthState, AuthStore)>, StartError> {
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
    let store = AuthStore::connect(database).await?;
    tracing::info!(store = store.kind(), "auth store ready");
    state_with(store.clone(), provider, passkeys, origin)
        .map(|state| Some((state, store)))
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
    state_with(
        AuthStore::Memory(MemoryAuthStore::new()),
        provider,
        passkeys,
        public_origin,
    )
}

/// [`state`] over an explicit store.
///
/// # Errors
/// As [`state`].
pub fn state_with(
    store: AuthStore,
    provider: Option<impl IdentityProvider>,
    passkeys: Option<PasskeyConfig>,
    public_origin: Url,
) -> Result<AuthState, AuthError> {
    let mut builder = store.into_builder(AuthState::builder(public_origin));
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
