# Quickstart: mbr-telemetry + mbr-metrics-text

```toml
# Cargo.toml
mbr-telemetry = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["otlp-http", "axum", "json"] }
mbr-metrics-text = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["axum"] }
```

```rust
use std::sync::Arc;
use mbr_telemetry::{TelemetryConfig, axum::trace_layer};
use mbr_metrics_text::{Registry, axum::metrics_router};

#[tokio::main]
async fn main() {
    let config = TelemetryConfig::from_env("APP")                   // OTEL_*, APP_LOG, APP_LOG_FORMAT
        .into_builder().service_version(env!("CARGO_PKG_VERSION")).finish();
    let guard = mbr_telemetry::init(config);                        // never fails; fmt-only without a collector
    let registry = Arc::new(Registry::new());
    let app = axum::Router::new()
        .route("/", axum::routing::get(|| async { "hi" }))
        .merge(metrics_router(registry.clone()))
        .layer(trace_layer().finish());
    // ... serve `app` (see 005) ...
    guard.shutdown().await;                                         // flush spans/metrics/logs before exit
}
```

Run locally: `APP_LOG=debug cargo run` (text logs on stderr). Export: `OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318 cargo run`. Every variable: [contracts/env-vars.md](contracts/env-vars.md).
