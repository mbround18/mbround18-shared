//! Axum adapter for `mbr-auth-core`: `__Host-` cookies, the CSRF layer, session extractors,
//! `/auth/*` routes and one-line store wiring.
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

mod cookie;
mod error;
mod extract;
mod layers;
mod routes;
mod state;

pub use cookie::{CookieConfig, SameSite, cookie_value};
pub use error::{AuthRejection, no_store};
pub use extract::{ManagementUser, OptionalUser, SessionUser};
pub use layers::{ApiKeyId, CsrfLayer, CurrentPrincipal, Principal, PrincipalLayer};
pub use routes::routes;
pub use state::{AuthState, AuthStateBuilder, RoutePaths};

/// Header the CSRF token travels in on state-changing requests.
pub const CSRF_HEADER: &str = "x-csrf-token";
