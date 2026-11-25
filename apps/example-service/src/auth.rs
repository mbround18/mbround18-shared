//! Login for the example service.
//!
//! [`Providers`] declares the OIDC browser provider and/or `mbr-auth-passkeys` handles passkeys;
//! `mbr-auth-axum` adds cookies, CSRF and the `/auth/*` routes over the store [`AuthStore`]
//! picks from `DATABASE_URL`: Postgres, SQLite, or memory when unset.
//!
//! Auth is optional: with neither `OIDC_ISSUER` nor `PASSKEYS_ENABLED` in the environment the
//! service runs without it. Passkeys alone make a passkey-only deployment.
//!
//! Machine clients are separate: `BEARER_ISSUER` + `BEARER_JWKS_URL` put `/api/admin` behind
//! `mbr-auth-jwt`'s [`BearerLayer`] with the `admin` scope required (see [`bearer_from_env`]).
//!
//! Spec 016 routes: `GET /api/ops` needs the `admin` role (`#[require_role]`) and
//! `POST /api/deploy` needs a passkey approval for that exact request (`#[require_approval]`).

use std::sync::Arc;

use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbr_auth_axum::store::{PgAuthStore, SqliteAuthStore};
use mbr_auth_axum::{
    AuthState, AuthStateBuilder, AuthedUser, BearerClaims, BearerLayer, CsrfLayer, SessionUser,
    require_approval, require_role, routes,
};
use mbr_auth_core::{AuthError, IdentityProvider, MemoryAuthStore, Session};
use mbr_auth_jwt::{
    AccessTokenConfig, AccessTokenVerifier, JwksCache, JwksConfig, JwksFetch, JwksHealth,
    ReqwestFetch,
};
use mbr_auth_passkeys::PasskeyConfig;
use mbr_auth_providers::{ProviderLoadError, auth_providers};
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

/// Environment variable naming the issuer of machine access tokens; turns `/api/admin` on.
pub const BEARER_ISSUER: &str = "BEARER_ISSUER";

/// Environment variable naming the issuer's JWKS document; required with [`BEARER_ISSUER`].
pub const BEARER_JWKS_URL: &str = "BEARER_JWKS_URL";

/// Environment variable naming the audience access tokens must carry; defaults to
/// [`PUBLIC_ORIGIN`].
pub const BEARER_RESOURCE: &str = "BEARER_RESOURCE";

/// The scope `/api/admin` requires.
pub const ADMIN_SCOPE: &str = "admin";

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
    let providers = if oidc {
        Some(
            Providers::from_lookup(lookup, &origin)
                .await
                .map_err(|e| match &e {
                    ProviderLoadError::Discovery { id, .. } => {
                        StartError::dependency(format!("auth provider {id}"), e)
                    }
                    _ => StartError::other(e),
                })?,
        )
    } else {
        None
    };
    let store = AuthStore::connect(database).await?;
    tracing::info!(store = store.kind(), "auth store ready");
    let mut builder = store.clone().into_builder(AuthState::builder(origin));
    if let Some(providers) = providers {
        builder = builder.providers(providers);
    }
    if let Some(passkeys) = passkeys {
        builder = builder.passkeys(passkeys);
    }
    builder
        .finish()
        .map(|state| Some((state, store)))
        .map_err(StartError::other)
}

/// The identity providers this service accepts (spec 016).
///
/// The id `oidc` keeps the `OIDC_*` variable names. The generic claims preset matches the e2e
/// fake `IdP`; `OIDC_CLAIMS_PRESET=keycloak` switches to Keycloak roles and groups.
#[auth_providers(oidc(preset = generic))]
pub struct Providers;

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
        .route("/api/ops", get(ops))
        .route("/api/deploy", post(deploy))
        .with_state(auth.clone());
    api.merge(protected)
        .nest("/auth", routes(auth.clone()))
        .layer(CsrfLayer::new(auth.clone()))
        .layer(RateLimitLayer::new(SIGN_IN_RATE).with_key(SignInKey))
}

/// `GET /api/ops`: holders of the `admin` role (or a Keycloak realm role of that name) only.
#[require_role("admin")]
async fn ops(user: AuthedUser) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "user": user.id() }))
}

/// `POST /api/deploy`: runs only with a fresh passkey approval bound to this exact request.
#[require_approval]
async fn deploy(Json(request): Json<serde_json::Value>) -> Json<serde_json::Value> {
    tracing::info!("deploy approved");
    Json(serde_json::json!({ "deployed": request }))
}

async fn me(SessionUser(session): SessionUser) -> Json<example_contracts::Me> {
    Json(me_from_session(&session))
}

/// The [`example_contracts::Me`] view of `session`, shared by `GET /api/me` and GraphQL `me`.
#[must_use]
pub fn me_from_session(session: &Session) -> example_contracts::Me {
    example_contracts::Me {
        user_id: session.user_id.to_string(),
        email: session.identity.email.clone(),
        display_name: session.identity.display_name.clone(),
        roles: session
            .identity
            .roles
            .iter()
            .map(|r| r.as_str().to_owned())
            .collect(),
    }
}

/// The verifier behind `/api/admin`; `None` without [`BEARER_ISSUER`].
///
/// Reads [`BEARER_ISSUER`], [`BEARER_JWKS_URL`] and [`BEARER_RESOURCE`] (or [`PUBLIC_ORIGIN`]).
/// Nothing is fetched here: the first request (or the `auth-jwks` health check) fills the key
/// cache.
///
/// # Errors
/// [`StartError::Other`] for a missing `BEARER_JWKS_URL`, a resource that is neither set nor
/// derivable from `PUBLIC_ORIGIN`, an unparsable URL, or an HTTP client that cannot start.
pub fn bearer_from_env(
    lookup: &impl Lookup,
) -> Result<Option<Arc<AccessTokenVerifier<ReqwestFetch>>>, StartError> {
    let Some(issuer) = lookup.get(BEARER_ISSUER) else {
        return Ok(None);
    };
    let url = |name: &str, raw: &str| {
        Url::parse(raw).map_err(|e| StartError::other(AuthError::Config(format!("{name}: {e}"))))
    };
    let issuer = url(BEARER_ISSUER, &issuer)?;
    let jwks = lookup
        .get(BEARER_JWKS_URL)
        .ok_or_else(|| {
            StartError::other(AuthError::Config(format!(
                "{BEARER_JWKS_URL} is required with {BEARER_ISSUER}"
            )))
        })
        .and_then(|raw| url(BEARER_JWKS_URL, &raw))?;
    let resource = match (lookup.get(BEARER_RESOURCE), lookup.get(PUBLIC_ORIGIN)) {
        (Some(raw), _) => url(BEARER_RESOURCE, &raw)?,
        (None, Some(raw)) => url(PUBLIC_ORIGIN, &raw)?,
        (None, None) => {
            return Err(StartError::other(AuthError::Config(format!(
                "{BEARER_RESOURCE} or {PUBLIC_ORIGIN} is required with {BEARER_ISSUER}"
            ))));
        }
    };
    let fetch = ReqwestFetch::new().map_err(StartError::other)?;
    bearer_verifier(issuer, jwks, resource, fetch)
        .map(Some)
        .map_err(StartError::other)
}

/// An admin-scoped verifier for access tokens from `issuer` whose keys come from `jwks` via
/// `fetch`, with `resource` as the required audience. Tests pass an in-process fetch.
///
/// # Errors
/// [`AuthError::Config`] when the verifier configuration is rejected.
pub fn bearer_verifier<F: JwksFetch>(
    issuer: Url,
    jwks: Url,
    resource: Url,
    fetch: F,
) -> Result<Arc<AccessTokenVerifier<F>>, AuthError> {
    let clock = Arc::new(SystemClock);
    let cache = Arc::new(JwksCache::new(
        JwksConfig::new(jwks, issuer.as_str().trim_end_matches('/')),
        fetch,
        clock.clone(),
    ));
    let cfg = AccessTokenConfig::new(issuer, resource).required_scopes([ADMIN_SCOPE]);
    AccessTokenVerifier::new(cfg, cache, clock)
        .map(Arc::new)
        .map_err(AuthError::from)
}

/// The soft health check for the verifier's key cache (`auth-jwks`): fetches once if it never
/// has, degraded when the keys are stale.
#[must_use]
pub fn jwks_health<F: JwksFetch>(verifier: &AccessTokenVerifier<F>) -> JwksHealth<F> {
    JwksHealth::new(Arc::clone(verifier.cache()))
}

/// `/api/admin` behind [`BearerLayer`].
///
/// 401 with a `WWW-Authenticate` challenge without a valid token, 403 `insufficient_scope`
/// without [`ADMIN_SCOPE`]. Independent of the cookie login, so it composes with or without
/// [`with_auth`].
pub fn with_admin<F: JwksFetch>(api: Router, verifier: Arc<AccessTokenVerifier<F>>) -> Router {
    let admin = Router::new()
        .route("/api/admin", get(admin))
        .layer(BearerLayer::new(verifier));
    api.merge(admin)
}

async fn admin(BearerClaims(claims): BearerClaims) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "subject": claims.subject,
        "clientId": claims.client_id,
        "scopes": claims.scopes,
    }))
}
