# mbr-metrics-text

A Prometheus text-format metrics registry with declared label values and no OpenTelemetry
dependency. Counters, gauges and histograms are created from a `Registry` with every allowed
label value listed up front; an undeclared value is an error at the call site, never a new
series, so cardinality cannot grow by accident. `render()` produces the exposition format and
`metrics_router` serves it at `GET /metrics`.

```toml
[dependencies]
mbr-metrics-text = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["axum"] }
```

```rust
use std::sync::Arc;
use mbr_metrics_text::{Buckets, Registry};
use mbr_metrics_text::axum::metrics_router;

let registry = Arc::new(Registry::new());
let requests = registry.counter(
    "http_requests_total",
    "HTTP requests",
    &[("method", &["GET", "POST"]), ("status", &["2xx", "4xx", "5xx"])],
)?;
let latency = registry.histogram(
    "http_request_duration_seconds",
    "Latency",
    &[("route", &["/", "/api"])],
    Buckets::latency(),
)?;

requests.with(&["GET", "2xx"])?.inc();
latency.with(&["/"])?.observe(0.012);
assert!(requests.with(&["PUT", "2xx"]).is_err()); // undeclared value

let app: axum::Router = axum::Router::new().merge(metrics_router(registry.clone()));
# Ok::<(), mbr_metrics_text::MetricsError>(())
```

For compile-time bounds implement `LabelValue` on an enum and use `TypedCounter<L>`,
`TypedGauge<L>` or `TypedHistogram<L>`; `with(L)` is then infallible and every variant renders
from the start. To ship the same numbers over OTLP, enable `mbr-telemetry`'s `metrics-text`
feature and register a `TextMetricsBridge`.

- Operator guide: [`docs/guides/telemetry.md`](../../docs/guides/telemetry.md) (section "Serving `/metrics`")
- Adoption summary for assistants: [`llms.md`](llms.md)
- Features: `axum` (`metrics_router`, `metrics_handler`)
