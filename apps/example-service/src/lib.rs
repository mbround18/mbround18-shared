//! The example service's HTTP surface, kept in a library so `tests/http.rs` can drive it in
//! memory. `main.rs` owns configuration and binds the port with `mbr-server`.
#![forbid(unsafe_code)]

pub mod auth;
pub mod capture;
pub mod db;
pub mod events;
pub mod flags;
pub mod notes;
pub mod otel;
pub mod schema;
pub mod uploads;

use std::io;
use std::time::Duration;

use axum::{Json, Router, routing::get};
use mbr_errors::ApiError;
use mbr_health::{
    HealthChecks, HealthChecksBuilder, HealthFormat, Readiness, StaticCheck, health_router,
};

/// How long `GET /api/slow` takes; long enough for a SIGTERM to land mid-request.
pub const SLOW_REQUEST: Duration = Duration::from_millis(500);

/// The API routes.
///
/// `/api/hello`, `/api/slow`, a route that demonstrates log-and-hide errors, the idempotent
/// `/api/notes` (see [`notes`]), the `/api/capture/*` demo (see [`capture`]) and the `/otel/v1/*` telemetry sink (see [`otel`]).
pub fn api() -> Router {
    Router::new()
        .route("/api/hello", get(hello))
        .route("/api/slow", get(slow))
        .route("/api/boom", get(boom))
        .merge(notes::routes())
        .merge(capture::routes())
        .merge(otel::routes())
}

/// The health checks without the probe routes, so `main.rs` can hand them to
/// `mbr_server::HealthRoutes` (which adds the `serving` flag) and tests can call `finish()`.
#[must_use]
pub fn checks(readiness: Readiness) -> HealthChecksBuilder {
    HealthChecks::new()
        .hard("readiness", readiness)
        .soft("static", StaticCheck::up("static"))
        .format(HealthFormat::Json)
}

/// API plus probe routes in one router, for in-memory tests.
pub fn app(readiness: Readiness) -> Router {
    api().merge(health_router(checks(readiness).finish()))
}

/// [`app`] with login wired in (see [`auth::with_auth`]).
pub fn app_with_auth(readiness: Readiness, auth: &mbr_auth_axum::AuthState) -> Router {
    auth::with_auth(api(), auth).merge(health_router(checks(readiness).finish()))
}

async fn hello() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "message": "hello" }))
}

/// Sleeps for [`SLOW_REQUEST`] then answers; the graceful-shutdown test holds this open.
async fn slow() -> Json<serde_json::Value> {
    tokio::time::sleep(SLOW_REQUEST).await;
    Json(serde_json::json!({ "message": "slow" }))
}

/// Always fails with an internal error. The client sees `internal server error`; the cause
/// (`disk on fire`) is logged once at `ERROR`.
async fn boom() -> Result<Json<serde_json::Value>, ApiError> {
    Err(ApiError::internal(io::Error::other("disk on fire")))
}
