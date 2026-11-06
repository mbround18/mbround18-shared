//! Body limit: declared and streamed bodies over the cap are refused.
mod common;

use axum::body::Body;
use http::{Method, StatusCode};
use mbr_server_layers::Hardening;
use mbr_testkit_http::{request, send_raw};

#[tokio::test]
async fn declared_length_over_limit_is_413_before_the_handler() {
    let app = Hardening::new().body_limit(Some(8)).apply(common::app());
    let req = request(Method::POST, "/echo")
        .header("content-length", "9")
        .body(Body::from("123456789"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, _, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(common::code(&body), "payload_too_large");
}

#[tokio::test]
async fn streamed_body_over_limit_is_refused() {
    let app = Hardening::new().body_limit(Some(8)).apply(common::app());
    let stream = futures_util::stream::iter([Ok::<_, std::io::Error>("12345"), Ok("6789")]);
    let req = request(Method::POST, "/echo")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, _, _) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn under_limit_passes_and_none_disables() {
    let app = Hardening::new().body_limit(Some(8)).apply(common::app());
    let req = request(Method::POST, "/echo")
        .body(Body::from("12345678"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, _, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "12345678");

    let app = Hardening::new().body_limit(None).apply(common::app());
    let big = "x".repeat(3 * 1024 * 1024);
    let req = request(Method::POST, "/echo")
        .body(Body::from(big.clone()))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, _, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), big.len());
}
