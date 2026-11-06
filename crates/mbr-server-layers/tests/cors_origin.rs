//! CORS preflight headers and the same-origin gate decisions.
mod common;

use http::{Method, StatusCode};
use mbr_server_layers::{CorsConfig, Hardening, Origin, SameOriginForMutations};
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};
use std::sync::Arc;

fn cors() -> CorsConfig {
    CorsConfig::new(["https://app.example"
        .parse::<Origin>()
        .unwrap_or_else(|e| panic!("{e}"))])
}

#[tokio::test]
async fn preflight_from_allowed_origin() {
    let app = Hardening::new().cors(Some(cors())).apply(common::app());
    let req = request(Method::OPTIONS, "/echo")
        .header("origin", "https://app.example")
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "content-type")
        .empty();
    let (status, headers, _) = send_raw(&app, req).await;
    assert!(status.is_success(), "{status}");
    assert_eq!(
        headers["access-control-allow-origin"],
        "https://app.example"
    );
    assert_eq!(headers["access-control-allow-credentials"], "true");
    assert_eq!(
        headers["access-control-allow-methods"],
        "GET,POST,PUT,PATCH,DELETE,OPTIONS"
    );
    assert_eq!(
        headers["access-control-allow-headers"],
        "content-type,authorization,x-request-id"
    );
    assert_eq!(headers["access-control-max-age"], "600");
    assert_eq!(headers["vary"], "origin");
}

#[tokio::test]
async fn preflight_from_unknown_origin_gets_no_allow_origin() {
    let app = Hardening::new().cors(Some(cors())).apply(common::app());
    let req = request(Method::OPTIONS, "/echo")
        .header("origin", "https://other.example")
        .header("access-control-request-method", "POST")
        .empty();
    let (_, headers, _) = send_raw(&app, req).await;
    assert!(!headers.contains_key("access-control-allow-origin"));
}

#[tokio::test]
async fn simple_response_exposes_request_id() {
    let app = Hardening::new().cors(Some(cors())).apply(common::app());
    let req = request(Method::GET, "/")
        .header("origin", "https://app.example")
        .empty();
    let (status, headers, _) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["access-control-expose-headers"], "x-request-id");
}

async fn post(app: &axum::Router, headers: &[(&str, &str)]) -> (StatusCode, String) {
    let mut b = request(Method::POST, "/echo").header("host", "api.example");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let (status, _, body) = send_raw(app, b.json(&serde_json::json!({"a": 1}))).await;
    let code = if status.is_success() {
        String::new()
    } else {
        common::code(&body)
    };
    (status, code)
}

#[tokio::test]
async fn origin_gate_decisions() {
    let app = Hardening::new().cors(Some(cors())).apply(common::app());
    // Non-browser: no Origin, no Sec-Fetch-Site.
    assert_eq!(post(&app, &[]).await.0, StatusCode::OK);
    // Same origin via Origin == Host.
    assert_eq!(
        post(&app, &[("origin", "http://api.example")]).await.0,
        StatusCode::OK
    );
    // Allowed CORS origin.
    assert_eq!(
        post(&app, &[("origin", "https://app.example")]).await.0,
        StatusCode::OK
    );
    // Sec-Fetch-Site: same-origin without Origin.
    assert_eq!(
        post(&app, &[("sec-fetch-site", "same-origin")]).await.0,
        StatusCode::OK
    );
    // Cross-site.
    assert_eq!(
        post(
            &app,
            &[
                ("sec-fetch-site", "cross-site"),
                ("origin", "https://evil.example")
            ]
        )
        .await,
        (StatusCode::FORBIDDEN, "cross_site_request".to_owned())
    );
    // Unknown origin.
    assert_eq!(
        post(&app, &[("origin", "https://evil.example")]).await,
        (StatusCode::FORBIDDEN, "origin_not_allowed".to_owned())
    );
    // Opaque origin.
    assert_eq!(
        post(&app, &[("origin", "null")]).await,
        (StatusCode::FORBIDDEN, "origin_not_allowed".to_owned())
    );
}

#[tokio::test]
async fn browser_mutations_must_be_json() {
    let app = Hardening::new().apply(common::app());
    let req = request(Method::POST, "/echo")
        .header("host", "api.example")
        .header("origin", "http://api.example")
        .header("content-type", "text/plain")
        .header("content-length", "5")
        .body(axum::body::Body::from("hello"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (status, _, body) = send_raw(&app, req).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(common::code(&body), "json_required");
    // Safe methods are never gated.
    let req = request(Method::GET, "/")
        .header("origin", "https://evil.example")
        .empty();
    assert_eq!(send_raw(&app, req).await.0, StatusCode::OK);
}

#[tokio::test]
async fn exempt_prefix_bypasses_the_gate() {
    let policy = SameOriginForMutations {
        exempt_paths: vec!["/echo".to_owned()],
        ..SameOriginForMutations::default()
    };
    let app = Hardening::new()
        .origin_policy(Some(Arc::new(policy)))
        .apply(common::app());
    let req = request(Method::POST, "/echo")
        .header("origin", "https://evil.example")
        .header("content-type", "text/plain")
        .body(axum::body::Body::from("hook"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(send_raw(&app, req).await.0, StatusCode::OK);
}
