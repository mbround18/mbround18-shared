//! Request ids: fresh 32-hex, inbound ignored, present in extensions and in the error body.
mod common;

use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use http::{Method, StatusCode};
use mbr_errors::{ApiError, RequestId};
use mbr_server_layers::{Hardening, RequestIdLayer};
use mbr_testkit::FakeRandom;
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};

fn app() -> Router {
    Router::new()
        .route(
            "/id",
            get(|ext: axum::Extension<RequestId>| async move { ext.0.0 }),
        )
        .route(
            "/fail",
            get(|| async { ApiError::not_found("nope", "no such thing") }),
        )
}

#[tokio::test]
async fn ids_are_deterministic_with_a_seeded_source() {
    let app = Hardening::new()
        .request_id(Some(Arc::new(FakeRandom::from_seed(7))))
        .apply(app());
    let (status, headers, body) = send_raw(&app, request(Method::GET, "/id").empty()).await;
    assert_eq!(status, StatusCode::OK);
    let header = headers["x-request-id"].to_str().unwrap_or_default();
    assert_eq!(header.len(), 32);
    assert_eq!(
        body, header,
        "handler sees the same id as the response header"
    );
    let (_, headers2, _) = send_raw(&app, request(Method::GET, "/id").empty()).await;
    assert_ne!(
        headers2["x-request-id"], header,
        "every request gets its own id"
    );
}

#[tokio::test]
async fn inbound_header_is_ignored() {
    let app = Router::new().layer(RequestIdLayer::new()).merge(app());
    let app = app.layer(RequestIdLayer::new());
    let req = request(Method::GET, "/id")
        .header("x-request-id", "attacker-chosen")
        .empty();
    let (_, headers, body) = send_raw(&app, req).await;
    assert_ne!(headers["x-request-id"], "attacker-chosen");
    assert_ne!(body, "attacker-chosen");
}

#[tokio::test]
async fn error_bodies_carry_the_id() {
    let app = Hardening::new().apply(app());
    let (status, headers, body) = send_raw(&app, request(Method::GET, "/fail").empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        v["requestId"],
        headers["x-request-id"].to_str().unwrap_or_default()
    );
}
