//! SC-004 / FR-028: an unreachable or misconfigured collector never stops the service. The
//! binary starts, serves `/api/hello`, exits 0 on SIGTERM; the problem shows up on stderr.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::Service;

fn serve_then_stop(extra_env: &[(&str, &str)]) -> (String, String) {
    let service = Service::start(extra_env);
    let banner = service.banner.clone();
    assert!(banner.contains("example-service"), "{banner}");
    assert!(banner.contains("listening on"), "{banner}");
    let (status, body) = service.get("/api/hello");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("hello"), "{body}");
    service.sigterm();
    let (code, stderr) = service.wait(Duration::from_secs(5));
    assert_eq!(code, Some(0), "{stderr}");
    (banner, stderr)
}

#[test]
fn unreachable_collector_still_serves_and_exits_zero() {
    let (_, stderr) = serve_then_stop(&[
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:1"),
        ("OTEL_EXPORTER_OTLP_PROTOCOL", "http/protobuf"),
    ]);
    // The console subscriber is live: the startup event reached stderr.
    assert!(stderr.contains("configuration loaded"), "{stderr}");
    assert!(stderr.contains("exporting=true"), "{stderr}");
}

#[test]
fn invalid_endpoint_degrades_to_console_only() {
    let (_, stderr) = serve_then_stop(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "not a url")]);
    assert!(stderr.contains("exporting=false"), "{stderr}");
    assert!(
        stderr.contains("OTEL_EXPORTER_OTLP_ENDPOINT"),
        "warning names the variable: {stderr}"
    );
    assert!(
        !stderr.contains("not a url"),
        "value must not be echoed: {stderr}"
    );
    let warnings = stderr
        .lines()
        .filter(|l| l.contains("WARN") && l.contains("OTEL_EXPORTER_OTLP_ENDPOINT"))
        .count();
    assert_eq!(
        warnings, 1,
        "exactly one warning about the endpoint:\n{stderr}"
    );
}

#[test]
fn json_logs_go_to_stderr() {
    let (banner, stderr) = serve_then_stop(&[("APP_LOG_FORMAT", "json")]);
    assert!(
        !banner.contains('{'),
        "stdout stays a plain banner: {banner}"
    );
    let line = stderr
        .lines()
        .find(|l| l.contains("configuration loaded"))
        .unwrap_or_else(|| panic!("{stderr}"));
    let json: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(json["message"], "configuration loaded");
    assert_eq!(json["exporting"], false);
}
