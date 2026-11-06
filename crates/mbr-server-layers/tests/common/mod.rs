//! Shared helpers for the hardening integration tests.
#![allow(dead_code)]

use axum::Router;
use axum::routing::{get, post};
use bytes::Bytes;
use http::{HeaderMap, Method, StatusCode};
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};

/// A router with `/`, `/echo` (POST, returns the body), `/big` (2 KiB of text) and `/img`.
pub(crate) fn app() -> Router {
    Router::new()
        .route("/", get(|| async { "ok" }))
        .route("/echo", post(|body: Bytes| async move { body }))
        .route("/big", get(|| async { "x".repeat(2048) }))
        .route(
            "/img",
            get(|| async { ([(http::header::CONTENT_TYPE, "image/png")], vec![0u8; 4096]) }),
        )
}

pub(crate) async fn get_raw(app: &Router, path: &str) -> (StatusCode, HeaderMap, Bytes) {
    send_raw(app, request(Method::GET, path).empty()).await
}

pub(crate) fn code(body: &Bytes) -> String {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_else(|e| panic!("{e}"));
    v["code"].as_str().unwrap_or_default().to_owned()
}
