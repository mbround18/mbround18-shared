//! Contract tests for `contracts/api-error-json.md` with no features enabled.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;

use http::StatusCode;
use mbr_errors::{ApiError, ErrorFormat, RequestId, request_id};

#[test]
fn simple_body_without_request_id() {
    let rendered = ApiError::not_found("user_not_found", "no such user").render();
    assert_eq!(rendered.status, StatusCode::NOT_FOUND);
    assert_eq!(rendered.content_type, "application/json");
    assert_eq!(
        rendered.body,
        r#"{"error":"no such user","code":"user_not_found"}"#
    );
    assert!(rendered.request_id.is_none());
}

#[test]
fn simple_body_with_request_id() {
    let rendered = ApiError::not_found("user_not_found", "no such user")
        .with_request_id("r1")
        .render();
    assert!(
        rendered.body.ends_with(r#","requestId":"r1"}"#),
        "{}",
        rendered.body
    );
    assert_eq!(rendered.request_id.as_deref(), Some("r1"));
}

#[test]
fn problem_body() {
    let rendered = ApiError::not_found("user_not_found", "no such user")
        .with_request_id("r1")
        .format(ErrorFormat::Problem)
        .render();
    assert_eq!(rendered.content_type, "application/problem+json");
    assert_eq!(
        rendered.body,
        r#"{"type":"about:blank","title":"Not Found","status":404,"code":"user_not_found","detail":"no such user","requestId":"r1"}"#
    );
}

#[test]
fn problem_title_for_unknown_status() {
    let rendered = ApiError::new(StatusCode::from_u16(499).unwrap(), "x", "y")
        .format(ErrorFormat::Problem)
        .render();
    assert!(
        rendered.body.contains(r#""title":"Error""#),
        "{}",
        rendered.body
    );
}

#[test]
fn constructors_map_statuses() {
    let cases = [
        (ApiError::bad_request("c", "m").status(), 400),
        (ApiError::unauthorized("c", "m").status(), 401),
        (ApiError::forbidden("c", "m").status(), 403),
        (ApiError::not_found("c", "m").status(), 404),
        (ApiError::conflict("c", "m").status(), 409),
        (ApiError::unprocessable("c", "m").status(), 422),
        (ApiError::too_many_requests("c", "m").status(), 429),
        (ApiError::internal(io::Error::other("x")).status(), 500),
    ];
    for (status, expected) in cases {
        assert_eq!(status.as_u16(), expected);
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "must be 4xx/5xx")]
fn non_error_status_panics_in_debug() {
    let _ = ApiError::new(StatusCode::OK, "x", "y");
}

#[cfg(not(debug_assertions))]
#[test]
fn non_error_status_clamps_in_release() {
    assert_eq!(
        ApiError::new(StatusCode::OK, "x", "y").status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[test]
fn display_hides_cause_and_debug_shows_it() {
    let err = ApiError::internal(io::Error::other("disk"));
    let shown = err.to_string();
    assert_eq!(
        shown,
        "500 Internal Server Error internal: internal server error"
    );
    assert!(!shown.contains("disk"));
    assert!(format!("{err:?}").contains("disk"));
    assert_eq!(err.kind(), std::any::type_name::<io::Error>());
    assert!(std::error::Error::source(&err).is_some());
    let rendered = err.render();
    assert!(!rendered.body.contains("disk"), "{}", rendered.body);
    assert_eq!(
        rendered.body,
        r#"{"error":"internal server error","code":"internal"}"#
    );
}

#[test]
fn accessors() {
    let err = ApiError::forbidden("nope", "denied").with_request_id("r2");
    assert_eq!(err.code(), "nope");
    assert_eq!(err.message(), "denied");
    assert_eq!(err.request_id(), Some("r2"));
    assert_eq!(err.kind(), "nope");
}

#[tokio::test]
async fn request_id_from_scope() {
    let rendered = request_id::scope(RequestId("s1".into()), async {
        assert_eq!(request_id::current(), Some(RequestId::from("s1")));
        ApiError::forbidden("f", "g").render()
    })
    .await;
    assert!(
        rendered.body.contains(r#""requestId":"s1""#),
        "{}",
        rendered.body
    );
    assert!(request_id::current().is_none());
    // An explicit id wins over the scope.
    let rendered = request_id::scope(RequestId("s1".into()), async {
        ApiError::forbidden("f", "g").with_request_id("x").render()
    })
    .await;
    assert_eq!(rendered.request_id.as_deref(), Some("x"));
}

#[test]
fn serde_json_conversion_is_always_available() {
    let err: ApiError = serde_json::from_str::<u8>("x").unwrap_err().into();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    assert_eq!(err.code(), "invalid_json");
    assert_eq!(err.message(), "invalid JSON body");
}
