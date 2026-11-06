//! Load shedding, timeouts, metrics and their log lines.
mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::{Router, routing::get};
use http::{Method, StatusCode};
use mbr_metrics_text::Registry;
use mbr_server_layers::Hardening;
use mbr_testkit_http::{RequestBuilderExt as _, capture_logs, request, send_raw};
use tokio::sync::Notify;
use tracing::Level;

fn gated() -> (Router, Arc<Notify>) {
    let release = Arc::new(Notify::new());
    let r = Arc::clone(&release);
    let router = Router::new().route(
        "/slow",
        get(move || {
            let r = Arc::clone(&r);
            async move {
                r.notified().await;
                "done"
            }
        }),
    );
    (router, release)
}

#[tokio::test]
async fn concurrency_limit_sheds_with_503() {
    let logs = capture_logs();
    let (router, release) = gated();
    let app = Hardening::new()
        .concurrency_limit(1)
        .timeout(None)
        .apply(router);
    let first = {
        let app = app.clone();
        tokio::spawn(async move { send_raw(&app, request(Method::GET, "/slow").empty()).await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    let (status, headers, body) = send_raw(&app, request(Method::GET, "/slow").empty()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers["retry-after"], "2");
    assert_eq!(common::code(&body), "overloaded");
    release.notify_waiters();
    release.notify_one();
    let (status, _, body) = first.await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "done");
    let ev = logs
        .find(Level::WARN, "shed")
        .unwrap_or_else(|| panic!("no shed warning: {:?}", logs.events()));
    assert_eq!(ev.target, "mbr_server_layers::overload");
    assert_eq!(ev.fields["status"], "503");
    assert_eq!(ev.fields["path"], "/slow");
    assert_eq!(ev.fields["method"], "GET");
}

#[tokio::test(start_paused = true)]
async fn timeout_answers_with_configured_status() {
    let logs = capture_logs();
    let (router, _release) = gated();
    let app = Hardening::new()
        .timeout(Some(Duration::from_millis(50)))
        .timeout_status(StatusCode::GATEWAY_TIMEOUT)
        .unwrap_or_else(|e| panic!("{e}"))
        .apply(router);
    let (status, _, body) = send_raw(&app, request(Method::GET, "/slow").empty()).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(common::code(&body), "request_timeout");
    let ev = logs
        .find(Level::WARN, "timed out")
        .unwrap_or_else(|| panic!("{:?}", logs.events()));
    assert_eq!(ev.fields["status"], "504");
}

#[test]
fn timeout_status_is_validated() {
    assert!(Hardening::new().timeout_status(StatusCode::OK).is_err());
    assert!(
        Hardening::new()
            .timeout_status(StatusCode::REQUEST_TIMEOUT)
            .is_ok()
    );
}

#[tokio::test]
async fn metrics_count_requests_but_not_probes() {
    let registry = Arc::new(Registry::new());
    let router = common::app().route("/healthz", get(|| async { "ok" }));
    let app = Hardening::new()
        .metrics(&registry)
        .unwrap_or_else(|e| panic!("{e}"))
        .apply(router);
    common::get_raw(&app, "/").await;
    common::get_raw(&app, "/").await;
    common::get_raw(&app, "/missing").await;
    common::get_raw(&app, "/healthz").await;
    let text = registry.render();
    assert!(
        text.contains(r#"http_requests_total{method="GET",status_class="2xx"} 2"#),
        "{text}"
    );
    assert!(
        text.contains(r#"http_requests_total{method="GET",status_class="4xx"} 1"#),
        "{text}"
    );
    assert!(
        text.contains("http_request_duration_seconds_count{method=\"GET\",status_class=\"2xx\"} 2"),
        "{text}"
    );
    assert!(
        Hardening::new().metrics(&registry).is_err(),
        "second registration is a duplicate"
    );
}
