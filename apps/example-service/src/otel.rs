//! A stand-in for the same-origin OTLP proxy.
//!
//! `POST /otel/v1/logs` and `/otel/v1/metrics` answer 204 and discard the body. A real
//! deployment forwards these to the collector (see `docs/guides/offline.md`); the browser never
//! talks to the collector directly.

use axum::{Router, http::StatusCode, routing::post};

/// `POST /otel/v1/logs` and `POST /otel/v1/metrics`, both 204.
pub fn routes() -> Router {
    Router::new()
        .route("/otel/v1/logs", post(accepted))
        .route("/otel/v1/metrics", post(accepted))
}

async fn accepted() -> StatusCode {
    StatusCode::NO_CONTENT
}
