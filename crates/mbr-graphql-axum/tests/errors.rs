//! Error classification and the `graphql.internal_error` log (US1). Every test captures
//! logs, so they live in their own binary.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use mbr_graphql_axum::GraphqlApp;
use mbr_testkit_http::capture_logs;
use support::{first_code, inject, query, schema};
use tracing::Level;

fn app(id: Option<&str>) -> axum::Router {
    inject(
        GraphqlApp::builder(schema()).finish().unwrap().router(),
        id,
        None,
    )
}

#[tokio::test]
async fn api_error_keeps_code_status_and_request_id() {
    let _logs = capture_logs();
    let (status, body) = query(&app(Some("rid-7")), "{ ping notFound }").await;
    assert_eq!(status, 200);
    let ext = &body["errors"][0]["extensions"];
    assert_eq!(ext["code"], "NOT_FOUND", "{body}");
    assert_eq!(ext["status"], 404);
    assert_eq!(ext["requestId"], "rid-7");
    assert_eq!(body["errors"][0]["message"], "no such user");
    assert_eq!(body["data"]["ping"], "pong", "partial data kept: {body}");
}

#[tokio::test]
async fn request_id_absent_without_layer() {
    let _logs = capture_logs();
    let (_, body) = query(&app(None), "{ notFound }").await;
    assert!(
        body["errors"][0]["extensions"].get("requestId").is_none(),
        "{body}"
    );
}

#[tokio::test]
async fn unclassified_error_is_hidden_and_logged_once() {
    let logs = capture_logs();
    let (_, body) = query(&app(Some("rid-8")), "{ boomAnyhow }").await;
    assert_eq!(body["errors"][0]["message"], "internal error", "{body}");
    assert_eq!(first_code(&body), "INTERNAL");
    assert_eq!(body["errors"][0]["extensions"]["requestId"], "rid-8");
    assert!(!body.to_string().contains("hunter2"));
    logs.assert_once(Level::ERROR, "graphql.internal_error");
    let ev = logs.find(Level::ERROR, "graphql.internal_error").unwrap();
    assert_eq!(ev.fields["request_id"], "rid-8");
    assert!(
        ev.fields["error"].contains("hunter2"),
        "original message logged"
    );
}

#[tokio::test]
async fn panicking_resolver_is_internal() {
    let logs = capture_logs();
    let (status, body) = query(&app(Some("rid-9")), "{ boomPanic }").await;
    assert_eq!(status, 200);
    assert_eq!(first_code(&body), "INTERNAL", "{body}");
    assert_eq!(body["errors"][0]["message"], "internal error");
    assert!(!body.to_string().contains("resolver panicked"));
    logs.assert_once(Level::ERROR, "graphql.internal_error");
}

#[tokio::test]
async fn syntax_error_is_bad_request_with_message() {
    let _logs = capture_logs();
    let (status, body) = query(&app(None), "{ ping").await;
    assert_eq!(status, 200);
    assert_eq!(first_code(&body), "BAD_REQUEST", "{body}");
    assert_ne!(body["errors"][0]["message"], "internal error");
}

#[tokio::test]
async fn multipart_without_upload_is_415() {
    let _logs = capture_logs();
    let req = http::Request::post("/graphql")
        .header("content-type", "multipart/form-data; boundary=x")
        .body(axum::body::Body::from("--x--"))
        .unwrap();
    let resp = mbr_testkit_http::oneshot(&app(None), req).await;
    assert_eq!(resp.status(), 415);
}

#[tokio::test]
async fn other_methods_are_405_with_allow() {
    let _logs = capture_logs();
    let req = http::Request::delete("/graphql")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = mbr_testkit_http::oneshot(&app(None), req).await;
    assert_eq!(resp.status(), 405);
    assert_eq!(resp.headers()["allow"], "POST");
}

/// A cross-site form can POST `text/plain` without a CORS preflight; only JSON is accepted.
#[tokio::test]
async fn non_json_content_types_are_415() {
    let _logs = capture_logs();
    let body = r#"{"query":"{ ping }"}"#;
    for ct in [
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        Some("application/jsonp"),
        None,
    ] {
        let mut req = http::Request::post("/graphql");
        if let Some(ct) = ct {
            req = req.header("content-type", ct);
        }
        let req = req.body(axum::body::Body::from(body)).unwrap();
        let resp = mbr_testkit_http::oneshot(&app(None), req).await;
        assert_eq!(resp.status(), 415, "{ct:?}");
    }
}

#[tokio::test]
async fn json_content_types_with_params_are_accepted() {
    let _logs = capture_logs();
    for ct in [
        "application/json",
        "Application/JSON; charset=utf-8",
        "application/graphql-response+json",
    ] {
        let req = http::Request::post("/graphql")
            .header("content-type", ct)
            .body(axum::body::Body::from(r#"{"query":"{ ping }"}"#))
            .unwrap();
        let resp = mbr_testkit_http::oneshot(&app(None), req).await;
        assert_eq!(resp.status(), 200, "{ct}");
    }
}
