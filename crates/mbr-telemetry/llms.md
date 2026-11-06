## Purpose
Tracing, OTLP export and HTTP request instrumentation for mbround18 services with hardened, environment-driven defaults. `init(config) -> Guard` never fails: no `OTEL_EXPORTER_OTLP_ENDPOINT` means console logging only; with one, spans, metrics and logs go over OTLP (HTTP/protobuf or gRPC, rustls). Any exporter problem degrades to console logs with one `warn`. `Guard::shutdown().await` flushes before exit. `axum::trace_layer()` names spans `"{METHOD} {route}"`, records the OTel HTTP semantic conventions, skips health and metrics routes and redacts auth material. `TelemetryConfig::from_env(prefix)` reads only the variables below through `mbr_config::Lookup`, so tests build configs from a `HashMap`.

## When not to use
- Do not call `init` more than once per process; the second call warns and returns `Guard::noop()`. Libraries never call it, only binaries.
- Do not use for Prometheus-style pull metrics on their own; that is `mbr-metrics-text` (optionally bridged here with the `metrics-text` feature).
- Do not drop the `Guard` on a current-thread runtime and expect a flush; call `guard.shutdown().await`.
- Do not read `OTEL_*` yourself next to it; go through `TelemetryConfig` so precedence and warnings stay consistent.

## Features
- `fmt` (default): the console `tracing_subscriber::fmt` layer. Always compiled; the feature exists for symmetry.
- `json`: JSON console output (`<P>_LOG_FORMAT=json`), one object per line, fields flattened.
- `otlp-http`: OTLP over HTTP/protobuf (`OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf`, the default protocol).
- `otlp-grpc`: OTLP over gRPC (`OTEL_EXPORTER_OTLP_PROTOCOL=grpc`).
- `otlp`: private umbrella enabled by both transports (SDK, providers, W3C propagation). Without a transport, `try_init` returns `FeatureNotCompiled`.
- `axum`: `mbr_telemetry::axum::trace_layer()` built on tower-http, plus `propagation` helpers.
- `metrics-text`: `bridge::TextMetricsBridge` exposing an `mbr-metrics-text` `Registry` through the OTel meter.
- `config-clap`: `From<mbr_config::args::OtelArgs> for TelemetryConfig`.
- `testing`: `mbr_telemetry::testing::in_memory()`, a scoped subscriber with in-memory span and log exporters.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `OTEL_SDK_DISABLED` | `false` | all `signals` false; fmt only; `exporting() == false` |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | unset | enables export; unset → fmt only. Invalid → `warn!` naming the variable, treated as unset (`init`) / `InvalidEndpoint` (`try_init`) |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` | derived | per-signal override; derived default is `<endpoint>/v1/traces` for HTTP, `<endpoint>` for gRPC |
| `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT` | derived | as above with `/v1/metrics` |
| `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT` | derived | as above with `/v1/logs` |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `http/protobuf` | selects exporter; `http/json` and unknown → `warn!`, default used. Requires the matching cargo feature; otherwise `FeatureNotCompiled` (degrades to fmt in `init`) |
| `OTEL_EXPORTER_OTLP_HEADERS` | unset | request headers; values are `SecretString`, never logged |
| `OTEL_SERVICE_NAME` | builder value, else `unknown_service` | `service.name`; falling back emits one `warn!` |
| `OTEL_SERVICE_INSTANCE_ID` | `$HOSTNAME`, else UUID v4 | `service.instance.id` |
| `OTEL_RESOURCE_ATTRIBUTES` | unset | extra resource attributes; malformed entries dropped with `warn!`; explicit keys (`service.name`, ...) are not overridden by this list |
| `OTEL_TRACES_SAMPLER` | `parentbased_always_on` | sampler |
| `OTEL_TRACES_SAMPLER_ARG` | `1.0` | ratio for `*traceidratio`; missing → `warn!` + 1.0 |
| `OTEL_METRIC_EXPORT_INTERVAL` | `60000` | periodic reader interval |
| `<P>_LOG` | `$RUST_LOG`, else `info` | log/span filter. Noise directives (research R5) are appended for targets the user did not mention |
| `RUST_LOG` | `info` | fallback for `<P>_LOG` |
| `<P>_LOG_FORMAT` | `text` | fmt layer format; `json` without the `json` cargo feature → `warn!` + text |
| `<P>_LOG_SINK` | `stderr` | fmt layer writer |
| `<P>_ENV` | `development` | `deployment.environment.name` (and legacy `deployment.environment`) |
| `<P>_OTEL_REQUIRE_PRIVATE` | `false` | `require_private_endpoint`; `validate()` then rejects public endpoints |
| `HOSTNAME` | unset | only as the instance-id fallback |

## Wiring example
```rust
use mbr_telemetry::TelemetryConfig;
use mbr_telemetry::axum::trace_layer;

#[tokio::main]
async fn main() {
    let config = TelemetryConfig::from_env("APP")
        .into_builder()
        .service_name(env!("CARGO_PKG_NAME"))
        .service_version(env!("CARGO_PKG_VERSION"))
        .finish();
    let guard = mbr_telemetry::init(config);               // never fails
    let app = axum::Router::new()
        .route("/", axum::routing::get(|| async { "hi" }))
        .layer(trace_layer().finish());                    // skips /healthz, /readyz, /metrics
    // ... serve `app` (see mbr-server) ...
    let _ = app;
    guard.shutdown().await;                                // flush before exit
}
```
Prefer `try_init` only in `check-config`-style commands that want the first problem as an `Err` instead of a warning.

## Test adapter
`mbr_telemetry::testing::in_memory()` (feature `testing`) returns `TestTelemetry { guard, spans, logs }`: a scoped subscriber (`set_default`, so tests in one binary do not collide) over `InMemorySpanExporter`/`InMemoryLogExporter` with synchronous processors. `spans.named("GET /users/{id}")`, `spans.finished()`, `logs.with_target("mbr_telemetry::init")`, `spans.shutdown_calls()`. `in_memory_with(&config)` applies a custom `TelemetryConfig`. For config tests, `TelemetryConfig::from_lookup("APP", &HashMap::from([...]))` and `validate_with(&FakeResolver)` (implement `mbr_telemetry::Resolver`) keep everything off the process environment and the network.
