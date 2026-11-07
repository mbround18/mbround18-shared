//! The `/otel/v1/*` sink the example web app's telemetry buffer posts to (spec 014, T052).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use example_service::app;
use mbr_health::Readiness;
use mbr_testkit_http::{request, send_raw};

#[tokio::test]
async fn otlp_logs_and_metrics_are_accepted_with_204() {
    let app = app(Readiness::flags(&[]));
    for path in ["/otel/v1/logs", "/otel/v1/metrics"] {
        let req = request("POST", path)
            .header("content-type", "application/json")
            .body(Body::from(r#"{"resourceLogs":[]}"#))
            .unwrap();
        let (status, _, body) = send_raw(&app, req).await;
        assert_eq!(status, 204, "{path}");
        assert!(body.is_empty());
    }
}
