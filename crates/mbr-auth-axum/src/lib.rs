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

#![forbid(unsafe_code)]

mod bearer;
mod cookie;
mod error;
mod extract;
mod layers;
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
pub use layers::{ApiKeyId, CsrfLayer, CurrentPrincipal, Principal, PrincipalLayer};
#[cfg(feature = "webhooks")]
pub use layers::{VerifiedWebhook, WebhookVerifyLayer, WebhookVerifyService};
pub use routes::routes;
pub use state::{AuthState, AuthStateBuilder, RoutePaths};

/// The database-backed stores, re-exported under the `postgres` / `sqlite` / `mongo` features so
/// a service depends on this crate alone: `AuthState::builder(origin).store(PgAuthStore::connect(&cfg).await?)`.
///
/// The Postgres and SQLite stores implement every port (`SessionStore`, `UserDirectory`,
/// `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore`); the MongoDB store implements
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
