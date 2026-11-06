//! The example service's HTTP surface, kept in a library so `tests/http.rs` can drive it in
//! memory. `main.rs` owns configuration; binding a port arrives with `mbr-server` (005).
#![forbid(unsafe_code)]

use std::io;

use axum::{Json, Router, routing::get};
use mbr_errors::ApiError;
use mbr_health::{HealthChecks, HealthFormat, Readiness, StaticCheck, health_router};

/// Build the router: health probes plus a route that demonstrates log-and-hide errors.
pub fn app(readiness: Readiness) -> Router {
    let checks = HealthChecks::new()
        .hard("readiness", readiness)
        .soft("static", StaticCheck::up("static"))
        .format(HealthFormat::Json)
        .finish();
    Router::new()
        .route("/api/boom", get(boom))
        .merge(health_router(checks))
}

/// Always fails with an internal error. The client sees `internal server error`; the cause
/// (`disk on fire`) is logged once at `ERROR`.
async fn boom() -> Result<Json<serde_json::Value>, ApiError> {
    Err(ApiError::internal(io::Error::other("disk on fire")))
}
