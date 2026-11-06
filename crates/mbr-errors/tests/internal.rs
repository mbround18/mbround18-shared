//! Log-once and hide-cause behaviour through `IntoResponse` (feature `axum`).
#![cfg(feature = "axum")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;

use axum::Router;
use axum::response::IntoResponse as _;
use axum::routing::get;
use http::StatusCode;
use mbr_errors::{ApiError, RequestId};
use mbr_testkit_http::{capture_logs, get_bytes};
use tracing::Level;

#[tokio::test]
async fn internal_logs_once_and_hides_cause() {
    let logs = capture_logs();
    let app = Router::new().route(
        "/boom",
        get(|| async {
            ApiError::internal(io::Error::other("disk on fire")).with_request_id("r9")
        }),
    );
    let (status, headers, body) = get_bytes(&app, "/boom").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(
        &body[..],
        br#"{"error":"internal server error","code":"internal","requestId":"r9"}"#
    );
    logs.assert_once(Level::ERROR, "disk on fire");
    let event = logs.find(Level::ERROR, "disk on fire").unwrap();
    assert_eq!(
        event.fields["error.kind"],
        std::any::type_name::<io::Error>()
    );
    assert_eq!(event.fields["request_id"], "r9");
    assert_eq!(event.fields["code"], "internal");
    assert_eq!(event.fields["status"], "500");
    assert_eq!(event.target, "mbr_errors");
}

#[tokio::test]
async fn response_extensions_carry_request_id() {
    let response = ApiError::internal(io::Error::other("x"))
        .with_request_id("r9")
        .into_response();
    assert_eq!(
        response.extensions().get::<RequestId>(),
        Some(&RequestId("r9".into()))
    );
    let response = ApiError::forbidden("f", "g").into_response();
    assert!(response.extensions().get::<RequestId>().is_none());
}

#[tokio::test]
async fn non_internal_cause_logs_at_warn() {
    let logs = capture_logs();
    let rendered = ApiError::conflict("dup", "already exists")
        .with_cause(io::Error::other("unique violation on users_email"))
        .render();
    assert_eq!(rendered.body, r#"{"error":"already exists","code":"dup"}"#);
    logs.assert_once(Level::WARN, "unique violation");
    assert_eq!(logs.count(Level::ERROR), 0);
    let logs = capture_logs();
    let _ = ApiError::forbidden("f", "g").render();
    assert_eq!(logs.count(Level::WARN), 0);
    assert_eq!(logs.count(Level::DEBUG), 1);
}
