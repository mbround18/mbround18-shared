# mbr-telemetry

Tracing, OTLP export and HTTP request instrumentation for mbround18 services, with hardened,
environment-driven defaults. `init` never fails: without a collector the service logs to the
console; with one, spans, metrics and logs ship over OTLP. Collector trouble degrades to console
logging with a single warning instead of stopping the process.

```toml
[dependencies]
mbr-telemetry = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["otlp-http", "axum", "json"] }
```

```rust
use mbr_telemetry::TelemetryConfig;
use mbr_telemetry::axum::trace_layer;

#[tokio::main]
async fn main() {
    let config = TelemetryConfig::from_env("APP") // OTEL_*, APP_LOG, APP_LOG_FORMAT, ...
        .into_builder()
        .service_name(env!("CARGO_PKG_NAME"))
        .service_version(env!("CARGO_PKG_VERSION"))
        .finish();
    let guard = mbr_telemetry::init(config); // never fails; console-only without a collector

    let app = axum::Router::new()
        .route("/", axum::routing::get(|| async { "hi" }))
        .layer(trace_layer().finish()); // "{METHOD} {route}" spans, health routes skipped

    // ... serve `app` ...
    let _ = app;
    guard.shutdown().await; // flush spans, metrics and logs before exit
}
```

Run locally with `APP_LOG=debug cargo run` (text logs on stderr). Export with
`OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318 cargo run`. Set `APP_OTEL_REQUIRE_PRIVATE=true`
in production to refuse collectors outside private address space.

- Operator guide: [`docs/guides/telemetry.md`](../../docs/guides/telemetry.md)
- Adoption summary for assistants: [`llms.md`](llms.md)
- Features: `otlp-http`, `otlp-grpc` (transports), `axum` (`trace_layer`), `json` (console
  format), `metrics-text` (bridge for `mbr-metrics-text`), `config-clap` (`From<OtelArgs>`),
  `testing` (in-memory exporters for tests)
