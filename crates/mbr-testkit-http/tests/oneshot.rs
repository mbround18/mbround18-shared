//! Contract tests for the in-process request helpers (`contracts/testkit-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbr_testkit_http::{RequestBuilderExt as _, get_bytes, get_json, request, send, send_json};
use serde_json::{Value, json};

fn app() -> Router {
    Router::new()
        .route("/echo", post(|Json(v): Json<Value>| async move { Json(v) }))
        .route("/text", get(|| async { "hi" }))
        .route(
            "/headers",
            get(|headers: HeaderMap| async move {
                let auth = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                Json(json!(auth))
            }),
        )
        .route(
            "/big",
            get(|| async { Body::from(vec![0u8; 17 * 1024 * 1024]) }),
        )
}

#[tokio::test]
async fn send_json_round_trips() {
    let (status, body): (StatusCode, Value) =
        send_json(&app(), "POST", "/echo", &json!({"a": 1})).await;
    assert_eq!((status, body), (StatusCode::OK, json!({"a": 1})));
}

#[tokio::test]
async fn wrong_method_is_405() {
    let (status, _body): (StatusCode, Value) = get_json(&app(), "/echo").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn get_bytes_returns_headers_and_body() {
    let (status, headers, body) = get_bytes(&app(), "/text").await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.contains_key("content-type"));
    assert_eq!(&body[..], b"hi");
}

#[tokio::test]
async fn bearer_header_reaches_the_handler() {
    let req = request("GET", "/headers").bearer("t").empty();
    let (status, body): (StatusCode, Value) = send(&app(), req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!("Bearer t"));
}

#[tokio::test]
#[should_panic(expected = "failed to deserialise")]
async fn type_mismatch_panics_readably() {
    let _: (StatusCode, u32) = get_json(&app(), "/text").await;
}

#[tokio::test]
#[should_panic(expected = "exceeded 16 MiB")]
async fn oversized_body_panics() {
    let _ = get_bytes(&app(), "/big").await;
}
