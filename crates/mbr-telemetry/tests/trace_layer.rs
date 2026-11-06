//! `trace_layer()` against an axum router with in-memory telemetry: the contract's six test
//! obligations plus the builder options.
#![cfg(all(feature = "axum", feature = "testing"))]
#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::http::StatusCode;
use axum::routing::get;
use mbr_telemetry::axum::{TraceLayerBuilder, trace_layer};
use mbr_telemetry::testing::{TestTelemetry, in_memory};
use mbr_testkit_http::{RequestBuilderExt as _, oneshot, request};
use opentelemetry::trace::{SpanId, Status, TraceId};
use opentelemetry_sdk::trace::SpanData;

const HTTP_TARGET: &str = "mbr_telemetry::http";

fn app(layer: TraceLayerBuilder) -> Router {
    Router::new()
        .route("/users/{id}", get(|| async { "ok" }))
        .route("/healthz", get(|| async { "ok" }))
        .route("/cb", get(|| async { "ok" }))
        .route("/boom", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .layer(layer.finish())
}

fn attr(span: &SpanData, key: &str) -> Option<String> {
    span.attributes
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .map(|kv| kv.value.to_string())
}

fn only_span(telemetry: &TestTelemetry) -> SpanData {
    let spans = telemetry.spans.finished();
    assert_eq!(spans.len(), 1, "{spans:#?}");
    spans.into_iter().next().unwrap()
}

#[tokio::test]
async fn matched_route_names_the_span() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let response = oneshot(&app, request("GET", "/users/42").empty()).await;
    assert_eq!(response.status(), StatusCode::OK);

    let span = only_span(&telemetry);
    assert_eq!(span.name, "GET /users/{id}");
    assert_eq!(attr(&span, "http.route").as_deref(), Some("/users/{id}"));
    assert_eq!(attr(&span, "url.path").as_deref(), Some("/users/42"));
    assert_eq!(attr(&span, "http.request.method").as_deref(), Some("GET"));
    assert_eq!(
        attr(&span, "http.response.status_code").as_deref(),
        Some("200")
    );
    assert_eq!(
        attr(&span, "network.protocol.version").as_deref(),
        Some("1.1")
    );
    assert_eq!(attr(&span, "url.scheme").as_deref(), Some("http"));
    assert!(attr(&span, "latency_ms").is_some());
    assert_eq!(span.status, Status::Unset);
    assert_eq!(attr(&span, "url.query"), None);

    let completed = telemetry.logs.with_target(HTTP_TARGET);
    assert_eq!(completed.len(), 1, "{completed:#?}");
    assert_eq!(completed[0].body, "request completed");
    assert_eq!(completed[0].attributes["status"], "200");
}

#[tokio::test]
async fn skipped_paths_get_no_span_and_no_event() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let response = oneshot(&app, request("GET", "/healthz").empty()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(telemetry.spans.finished().len(), 0);
    assert_eq!(telemetry.logs.with_target(HTTP_TARGET), Vec::new());
}

#[tokio::test]
async fn query_values_are_redacted() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    oneshot(&app, request("GET", "/cb?code=abc&foo=1").empty()).await;
    let span = only_span(&telemetry);
    assert_eq!(
        attr(&span, "url.query").as_deref(),
        Some("code=[redacted]&foo=1")
    );
}

#[tokio::test]
async fn traceparent_becomes_the_parent() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let req = request("GET", "/users/1")
        .header(
            "traceparent",
            "00-0af7651916cd43dd8448eb211c80319c-00f067aa0ba902b7-01",
        )
        .empty();
    oneshot(&app, req).await;
    let span = only_span(&telemetry);
    assert_eq!(
        span.span_context.trace_id(),
        TraceId::from_hex("0af7651916cd43dd8448eb211c80319c").unwrap()
    );
    assert_eq!(
        span.parent_span_id,
        SpanId::from_hex("00f067aa0ba902b7").unwrap()
    );
}

#[tokio::test]
async fn invalid_traceparent_is_a_fresh_root() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    oneshot(
        &app,
        request("GET", "/users/1")
            .header("traceparent", "garbage")
            .empty(),
    )
    .await;
    let span = only_span(&telemetry);
    assert_eq!(span.parent_span_id, SpanId::INVALID);
    assert!(span.span_context.trace_id() != TraceId::INVALID);
}

#[tokio::test]
async fn unmatched_route_is_named_unmatched() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let response = oneshot(&app, request("GET", "/nope").empty()).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let span = only_span(&telemetry);
    assert_eq!(span.name, "GET unmatched");
    assert_eq!(attr(&span, "http.route"), None);
    assert_eq!(
        attr(&span, "http.response.status_code").as_deref(),
        Some("404")
    );
    assert_eq!(span.status, Status::Unset);
}

#[tokio::test]
async fn server_errors_mark_the_span_and_log_once() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let response = oneshot(&app, request("GET", "/boom").empty()).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let span = only_span(&telemetry);
    // tracing-opentelemetry turns `otel.status_code = "ERROR"` into the span status.
    assert!(
        matches!(span.status, Status::Error { .. }),
        "{:?}",
        span.status
    );
    assert_eq!(
        attr(&span, "http.response.status_code").as_deref(),
        Some("500")
    );

    let events = telemetry.logs.with_target(HTTP_TARGET);
    let failed: Vec<_> = events
        .iter()
        .filter(|e| e.body == "request failed")
        .collect();
    assert_eq!(failed.len(), 1, "{events:#?}");
    assert_eq!(failed[0].severity, "ERROR");
    assert_eq!(failed[0].attributes["status"], "500");
}

#[tokio::test]
async fn access_log_can_be_disabled() {
    let telemetry = in_memory();
    let app = app(trace_layer().access_log(false));
    oneshot(&app, request("GET", "/users/1").empty()).await;
    assert_eq!(telemetry.spans.finished().len(), 1);
    assert_eq!(telemetry.logs.with_target(HTTP_TARGET), Vec::new());
}

#[tokio::test]
async fn also_skip_extends_and_skip_paths_replaces() {
    let telemetry = in_memory();
    let extended = app(trace_layer().also_skip(["/cb"]));
    oneshot(&extended, request("GET", "/cb").empty()).await;
    oneshot(&extended, request("GET", "/healthz").empty()).await;
    assert_eq!(telemetry.spans.finished().len(), 0);

    let replaced = app(trace_layer().skip_paths(["/cb"]));
    oneshot(&replaced, request("GET", "/healthz").empty()).await;
    let span = only_span(&telemetry);
    assert_eq!(attr(&span, "url.path").as_deref(), Some("/healthz"));
}

#[tokio::test]
async fn only_listed_non_credential_headers_are_recorded() {
    let telemetry = in_memory();
    // `authorization` is filtered by the builder; the debug assertion is covered by a unit test,
    // so list only safe names here.
    let app = app(trace_layer().record_headers(["x-request-id", "x-tenant"]));
    let req = request("GET", "/users/1")
        .header("x-request-id", "req-1")
        .header("authorization", "Bearer secret")
        .header("user-agent", "ua/1.0")
        .header("host", "api.example.com:8443")
        .empty();
    oneshot(&app, req).await;
    let span = only_span(&telemetry);
    assert_eq!(
        attr(&span, "http.request.header.x-request-id").as_deref(),
        Some("req-1")
    );
    assert_eq!(attr(&span, "http.request.header.x-tenant"), None);
    assert_eq!(attr(&span, "http.request.header.authorization"), None);
    assert!(
        !span
            .attributes
            .iter()
            .any(|kv| kv.value.to_string().contains("secret")),
        "{:#?}",
        span.attributes
    );
    assert_eq!(
        attr(&span, "user_agent.original").as_deref(),
        Some("ua/1.0")
    );
    assert_eq!(
        attr(&span, "server.address").as_deref(),
        Some("api.example.com")
    );
}

#[tokio::test]
async fn client_address_prefers_connect_info_unless_forwarded_is_trusted() {
    let peer: SocketAddr = "10.0.0.1:1234".parse().unwrap();

    let telemetry = in_memory();
    let untrusted = app(trace_layer());
    let req = request("GET", "/users/1")
        .header("x-forwarded-for", "203.0.113.9, 10.0.0.2")
        .header("x-forwarded-proto", "https")
        .extension(ConnectInfo(peer))
        .empty();
    oneshot(&untrusted, req).await;
    let span = only_span(&telemetry);
    assert_eq!(attr(&span, "client.address").as_deref(), Some("10.0.0.1"));
    assert_eq!(attr(&span, "url.scheme").as_deref(), Some("http"));
    telemetry.spans.clear();

    let trusted = app(trace_layer().trust_forwarded_headers(true));
    let req = request("GET", "/users/1")
        .header("x-forwarded-for", "203.0.113.9, 10.0.0.2")
        .header("x-forwarded-proto", "https")
        .extension(ConnectInfo(peer))
        .empty();
    oneshot(&trusted, req).await;
    let span = only_span(&telemetry);
    assert_eq!(
        attr(&span, "client.address").as_deref(),
        Some("203.0.113.9")
    );
    assert_eq!(attr(&span, "url.scheme").as_deref(), Some("https"));
    telemetry.spans.clear();

    // No peer, no trusted header: the field stays empty rather than guessing.
    oneshot(&untrusted, request("GET", "/users/1").empty()).await;
    let span = only_span(&telemetry);
    assert_eq!(attr(&span, "client.address"), None);
}

#[tokio::test]
async fn request_id_extension_is_recorded() {
    let telemetry = in_memory();
    let app = app(trace_layer());
    let req = request("GET", "/users/1")
        .extension(mbr_errors::RequestId::from("abc-123"))
        .empty();
    oneshot(&app, req).await;
    let span = only_span(&telemetry);
    assert_eq!(attr(&span, "request_id").as_deref(), Some("abc-123"));

    telemetry.spans.clear();
    oneshot(&app, request("GET", "/users/1").empty()).await;
    assert_eq!(attr(&only_span(&telemetry), "request_id"), None);
}
