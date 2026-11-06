//! Security headers, CSP builder output and compression behaviour.
mod common;

use http::{Method, StatusCode};
use mbr_server_layers::{Csp, Hardening, SecurityHeaders};
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};

#[tokio::test]
async fn default_header_set() {
    let app = Hardening::new().apply(common::app());
    let (_, headers, _) = common::get_raw(&app, "/").await;
    let mut got: Vec<String> = [
        "x-content-type-options",
        "x-frame-options",
        "referrer-policy",
        "permissions-policy",
        "content-security-policy",
        "cross-origin-opener-policy",
    ]
    .iter()
    .map(|n| format!("{n}: {}", headers[*n].to_str().unwrap_or_default()))
    .collect();
    got.sort();
    insta::assert_snapshot!(got.join("\n"));
}

#[tokio::test]
async fn handler_headers_win() {
    use axum::{Router, routing::get};
    let router = Router::new().route(
        "/",
        get(|| async { ([("x-frame-options", "SAMEORIGIN")], "ok") }),
    );
    let app = Hardening::new().apply(router);
    let (_, headers, _) = common::get_raw(&app, "/").await;
    assert_eq!(headers["x-frame-options"], "SAMEORIGIN");
    assert_eq!(headers["x-content-type-options"], "nosniff");
}

#[test]
fn csp_builder_renders() {
    let csp = Csp::strict()
        .script_src(["'self'", "https://cdn.example"])
        .connect_src(["'self'", "https://api.example"])
        .report_only(true);
    insta::assert_snapshot!(csp.to_string());
    assert_eq!(
        csp.header_name().as_str(),
        "content-security-policy-report-only"
    );
}

#[tokio::test]
async fn custom_headers_and_hsts() {
    let headers = SecurityHeaders::new()
        .hsts(true)
        .csp(Csp::empty().directive("default-src", ["'none'"]))
        .unset(&http::header::X_FRAME_OPTIONS);
    let app = Hardening::new()
        .security_headers(Some(headers))
        .apply(common::app());
    let (_, got, _) = common::get_raw(&app, "/").await;
    assert_eq!(
        got["strict-transport-security"],
        "max-age=63072000; includeSubDomains"
    );
    assert_eq!(got["content-security-policy"], "default-src 'none'");
    assert!(!got.contains_key("x-frame-options"));
}

#[tokio::test]
async fn compression_rules() {
    let app = Hardening::new().apply(common::app());
    let big = request(Method::GET, "/big")
        .header("accept-encoding", "gzip, br")
        .empty();
    let (status, headers, body) = send_raw(&app, big).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.contains_key("content-encoding"), "{headers:?}");
    assert!(body.len() < 2048, "{} bytes", body.len());

    let small = request(Method::GET, "/")
        .header("accept-encoding", "gzip, br")
        .empty();
    let (_, headers, body) = send_raw(&app, small).await;
    assert!(!headers.contains_key("content-encoding"));
    assert_eq!(body, "ok");

    let img = request(Method::GET, "/img")
        .header("accept-encoding", "gzip, br")
        .empty();
    let (_, headers, body) = send_raw(&app, img).await;
    assert!(!headers.contains_key("content-encoding"));
    assert_eq!(body.len(), 4096);

    let none = request(Method::GET, "/big").empty();
    let (_, headers, body) = send_raw(&app, none).await;
    assert!(!headers.contains_key("content-encoding"));
    assert_eq!(body.len(), 2048);
}
