//! `health_router()`: the four standard probe routes (feature `axum`).

use axum::Router;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http::header::{CACHE_CONTROL, CONTENT_TYPE};
use http::{HeaderValue, StatusCode};

use crate::registry::HealthChecks;
use crate::report::HealthFormat;

const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");
const TEXT: HeaderValue = HeaderValue::from_static("text/plain; charset=utf-8");
const JSON: HeaderValue = HeaderValue::from_static("application/json");

/// Liveness (`/healthz`, `/health/live`) and readiness (`/readyz`, `/health/ready`) routes.
///
/// Liveness never runs the checks and always answers `200 ok`. Readiness runs them all
/// concurrently and renders the [`Report`](crate::Report) in the registry's format. Every
/// response carries `Cache-Control: no-store`. Merge the result into any `Router<S>`.
pub fn health_router<S: Clone + Send + Sync + 'static>(checks: HealthChecks) -> Router<S> {
    Router::new()
        .route("/healthz", get(live))
        .route("/health/live", get(live))
        .route("/readyz", get(ready))
        .route("/health/ready", get(ready))
        .with_state(checks)
}

async fn live() -> Response {
    (
        StatusCode::OK,
        [(CACHE_CONTROL, NO_STORE), (CONTENT_TYPE, TEXT)],
        "ok",
    )
        .into_response()
}

async fn ready(State(checks): State<HealthChecks>) -> Response {
    let report = checks.run().await;
    let status =
        StatusCode::from_u16(report.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let (content_type, body) = match checks.format() {
        HealthFormat::Text => (TEXT, report.text()),
        HealthFormat::Json => (JSON, report.json().to_string()),
    };
    (
        status,
        [(CACHE_CONTROL, NO_STORE), (CONTENT_TYPE, content_type)],
        body,
    )
        .into_response()
}
