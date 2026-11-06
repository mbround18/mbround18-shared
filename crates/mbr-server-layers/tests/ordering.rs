//! Layer order: a 413 from the body limit still carries no request id (it is outermost), and a
//! rejection from the origin gate (innermost) carries request id and security headers.
mod common;

use axum::body::Body;
use http::{Method, StatusCode};
use mbr_server_layers::Hardening;
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};

#[tokio::test]
async fn body_limit_is_outside_request_id() {
    let app = Hardening::new().body_limit(Some(4)).apply(common::app());
    let req = request(Method::POST, "/echo")
        .header("content-type", "application/octet-stream")
        .header("content-length", "10")
        .body(Body::from("0123456789"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, headers, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(common::code(&body), "payload_too_large");
    assert!(!headers.contains_key("x-request-id"), "{headers:?}");
}

#[tokio::test]
async fn origin_gate_is_inside_everything_else() {
    let app = Hardening::new().apply(common::app());
    let req = request(Method::POST, "/echo")
        .header("origin", "https://evil.example")
        .header("host", "api.example")
        .empty();
    let (status, headers, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(common::code(&body), "origin_not_allowed");
    assert!(headers.contains_key("x-request-id"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
}
