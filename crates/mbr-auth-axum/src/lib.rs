//! Axum adapter for `mbr-auth-core`: `__Host-` cookies, the CSRF layer, session extractors,
//! bearer-token and API-key credentials, `/auth/*` routes and one-line store wiring.
//!
//! See `specs/006-auth/data-model.md` §5 and `contracts/http-routes.md`.
//!
//! ```no_run
//! use mbr_auth_axum::{AuthState, SessionUser, routes};
//! use mbr_auth_core::MemoryAuthStore;
//! # async fn demo(provider: mbr_auth_testkit::FakeProvider) -> Result<(), mbr_auth_core::AuthError> {
//! let public_origin = url::Url::parse("https://app.example.com").expect("url");
//! let auth = AuthState::builder(public_origin)
//!     .provider(provider)
//!     .store(MemoryAuthStore::new())
//!     .finish()?;
//! let app: axum::Router<AuthState> = axum::Router::new()
//!     .route(
//!         "/api/me",
//!         axum::routing::get(|SessionUser(s): SessionUser| async move {
//!             axum::Json(s.identity.clone())
//!         }),
//!     )
//!     .layer(auth.csrf_layer())
//!     .nest("/auth", routes(auth.clone()))
//!     .with_state(auth.clone());
//! # let _: axum::Router = app.with_state(auth);
//! # Ok(())
//! # }
//! ```
//!
//! Guard a route on a role or group with the Tower layer (or, with feature `macros`, the
//! `#[require_role]` / `#[require_group]` attributes); see `docs/guides/auth-providers.md`:
//!
//! ```no_run
//! use mbr_auth_axum::{AuthState, AuthedUser, RequireLayer};
//! use mbr_auth_core::{GroupPath, Requirement};
//! # fn demo(auth: AuthState) {
//! let ops = Requirement::Any(vec![
//!     Requirement::role("admin"),
//!     Requirement::group(GroupPath::parse("/ops").expect("path")),
//! ]);
//! let admin: axum::Router<AuthState> = axum::Router::new()
//!     .route(
//!         "/admin",
//!         axum::routing::get(|user: AuthedUser| async move { user.id() }),
//!     )
//!     .route_layer(RequireLayer::new(auth.clone(), ops).named("/admin"));
//! # let _ = admin;
//! # }
//! ```

#![forbid(unsafe_code)]

#[cfg(feature = "passkeys")]
pub mod approval;
mod audit;
mod bearer;
mod cookie;
mod error;
mod extract;
mod guard;
mod layers;
mod metrics;
mod registry;
mod routes;
mod state;
#[cfg(feature = "tower-sessions")]
pub mod tower_sessions;

pub use bearer::{
    ApiKeyResolver, BearerClaims, BearerLayer, BearerService, Credential, DynApiKeyResolver,
    SharedApiKeyResolver, bearer_token,
};
pub use cookie::{CookieConfig, SameSite, cookie_value};
pub use error::{AuthRejection, no_store};
pub use extract::{ManagementUser, OptionalUser, SessionUser};
pub use guard::{AuthedUser, Guard, RequireLayer, RequireService, RequirementMarker};
pub use layers::{ApiKeyId, CsrfLayer, CurrentPrincipal, Principal, PrincipalLayer};
// These features only bring the provider crate in; the routes take any provider.
#[cfg(any(feature = "oauth-github", feature = "oauth-discord"))]
use mbr_auth_oauth as _;
#[cfg(feature = "oidc")]
use mbr_auth_oidc as _;

#[cfg(feature = "webhooks")]
pub use layers::{VerifiedWebhook, WebhookVerifyLayer, WebhookVerifyService};
/// Require passkey approval on a handler (`passkeys` + `macros` features).
///
/// ```ignore
/// #[require_group("/ops")]
/// #[require_approval(window = "10m")]
/// async fn deploy(Json(req): Json<Value>) -> String { .. }
/// // Router::new().route("/deploy", post(deploy))
/// ```
///
/// Options: `window = "10m"` (max 15m), `ttl = "5m"` (max 10m), `body_limit = "4MiB"`,
/// `unbound_body`, `exempt_bearer(role("automation"))`. Sibling `#[require_*]` guards run
/// before any challenge is issued. See `approval::ApprovalSpec` for the semantics.
#[cfg(all(feature = "macros", feature = "passkeys"))]
pub use mbr_auth_macros::require_approval;
#[cfg(feature = "macros")]
pub use mbr_auth_macros::{require_all, require_any, require_group, require_role};
pub use registry::ProviderRegistry;
pub use routes::routes;
pub use state::{AuthState, AuthStateBuilder, RoutePaths};

/// The database-backed stores, re-exported under the `postgres` / `sqlite` / `mongo` features so
/// a service depends on this crate alone: `AuthState::builder(origin).store(PgAuthStore::connect(&cfg).await?)`.
///
/// The Postgres and SQLite stores implement every port (`SessionStore`, `UserDirectory`,
/// `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore`, `InvitationStore`); the MongoDB store implements
/// `SessionStore`, `UserDirectory` and `ChallengeStore` only, so it fits `store` but not
/// `store_with_passkeys`. All three implement `mbr_health::HealthCheck`.
pub mod store {
    #[cfg(feature = "mongo")]
    pub use mbr_auth_store_mongo as mongo;
    #[cfg(feature = "mongo")]
    pub use mbr_auth_store_mongo::MongoAuthStore;
    #[cfg(feature = "postgres")]
    pub use mbr_auth_store_postgres as postgres;
    #[cfg(feature = "postgres")]
    pub use mbr_auth_store_postgres::PgAuthStore;
    #[cfg(feature = "sqlite")]
    pub use mbr_auth_store_sqlite as sqlite;
    #[cfg(feature = "sqlite")]
    pub use mbr_auth_store_sqlite::SqliteAuthStore;
}

/// Header the CSRF token travels in on state-changing requests.
pub const CSRF_HEADER: &str = "x-csrf-token";

/// Items the `require_*` macros expand to. Not public API.
#[doc(hidden)]
pub mod __private {
    #[cfg(feature = "passkeys")]
    pub use crate::approval;
    pub use crate::audit::AuditEntry;
    pub use crate::state::AuthState;
    pub use axum;
    #[cfg(feature = "macros")]
    pub use inventory;
    pub use mbr_auth_core::{GroupPath, Requirement, ScopedRole};

    /// A group path the macro already validated.
    ///
    /// # Panics
    /// Never for macro output, which is checked at compile time.
    #[must_use]
    #[allow(clippy::expect_used)]
    pub fn group(path: &str) -> GroupPath {
        GroupPath::parse(path).expect("group path validated by the require_* macro")
    }
}
