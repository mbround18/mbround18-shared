//! Exporting config: a reachable-looking endpoint yields an exporting guard; a protocol whose
//! transport is not compiled degrades to console with one warning. One global init per process.
#![cfg(feature = "otlp-http")]
#![allow(clippy::unwrap_used)]

use mbr_telemetry::{Protocol, TelemetryConfig, TelemetryError, init, is_exporting, try_init};
use mbr_testkit_http::capture_logs;
use tracing::Level;
use url::Url;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exporting_guard_and_degradation() {
    let endpoint = Url::parse("http://127.0.0.1:1").unwrap();

    // A malformed endpoint variable is strict in try_init and leaves nothing installed.
    let bad = TelemetryConfig {
        endpoint: Some(endpoint.clone()),
        invalid_endpoints: vec![("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", "bad".into())],
        ..TelemetryConfig::default()
    };
    match try_init(bad) {
        Err(TelemetryError::InvalidEndpoint { variable, .. }) => {
            assert_eq!(variable, "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT");
        }
        other => panic!("{other:?}"),
    }

    #[cfg(not(feature = "otlp-grpc"))]
    {
        let grpc = TelemetryConfig::builder()
            .endpoint(endpoint.clone())
            .protocol(Protocol::Grpc)
            .finish();
        match try_init(grpc) {
            Err(TelemetryError::FeatureNotCompiled { cargo_feature, .. }) => {
                assert_eq!(cargo_feature, "otlp-grpc");
            }
            other => panic!("{other:?}"),
        }
    }

    // A public endpoint is refused when required.
    let public = TelemetryConfig::builder()
        .endpoint(Url::parse("http://93.184.216.34:4318").unwrap())
        .require_private_endpoint(true)
        .finish();
    assert!(matches!(
        try_init(public),
        Err(TelemetryError::PublicEndpoint { .. })
    ));

    // Nothing above installed anything, so the real init still works and exports.
    let logs = capture_logs();
    let guard = init(
        TelemetryConfig::builder()
            .service_name("svc")
            .endpoint(endpoint)
            .protocol(Protocol::HttpProtobuf)
            .finish(),
    );
    assert!(guard.exporting());
    assert!(is_exporting());
    assert_eq!(logs.count(Level::WARN), 0, "{:#?}", logs.events());
    drop(logs);
    tracing::info!("hello");
    // Connection failures are a runtime concern; shutdown completes regardless.
    tokio::time::timeout(std::time::Duration::from_secs(20), guard.shutdown())
        .await
        .expect("shutdown finished");
}
