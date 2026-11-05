# Contract: Prometheus text registry (`mbr-metrics-text`)

## API stability
`Registry`, `Counter`, `Gauge`, `Histogram`, `Buckets`, `LabelValue`, `MetricsError`, `render()`, `render_into()` and the handle types are the public surface; valheim.boop.ninja migrates by changing `telemetry_core::` to `mbr_metrics_text::`. Any rename found during the migration dry run (tasks T0xx) is fixed here, not there.

## Construction

```rust
use mbr_metrics_text::{Registry, Counter, Histogram, Buckets};
let registry = Arc::new(Registry::new());
let requests = registry.counter(
    "http_requests_total", "HTTP requests",
    &[("method", &["GET", "POST"]), ("status", &["2xx", "4xx", "5xx"])],
)?;
requests.with(&["GET", "2xx"])?.inc();
requests.with(&["PUT", "2xx"]) // → Err(MetricsError::UnknownLabel { metric: "http_requests_total", label: "method", value: "PUT" })
let latency = registry.histogram("http_request_duration_seconds", "Latency", &[("route", &["/", "/api"])], Buckets::latency())?;
latency.with(&["/"])?.observe(0.012);
```

Typed variant (compile-time bound):
```rust
#[derive(Copy, Clone)] enum Method { Get, Post }
impl LabelValue for Method { const NAMES: LabelNames = &["method"]; fn values(&self) -> Vec<&'static str> { vec![match self { Self::Get => "GET", Self::Post => "POST" }] } fn all() -> Vec<Self> { vec![Self::Get, Self::Post] } }
let c = TypedCounter::<Method>::new("requests_total", "Requests");
registry.register(Arc::new(c.clone()))?;
c.with(Method::Get).inc();   // infallible
```

Rules:
- Metric names and label names MUST match `[a-zA-Z_:][a-zA-Z0-9_:]*`; label names MUST NOT start with `__`. Violations → `InvalidName`.
- Registering the same metric name twice → `DuplicateName`.
- `with()` with the wrong number of values → `LabelArity`.
- Series are created lazily on first `with()`; unused declared combinations are not rendered (matches Prometheus client conventions). `TypedCounter::new` eagerly creates every `L::all()` combination so dashboards see zeros.
- All operations are lock-free after the handle exists (`Arc<AtomicU64>`); `with()` takes a read lock and, on first use, a write lock.

## Exposition format (`render()`)

Families are rendered in registration order; within a family, series are sorted by label values (BTreeMap order). Exactly:

```
# HELP http_requests_total HTTP requests
# TYPE http_requests_total counter
http_requests_total{method="GET",status="2xx"} 3
# HELP http_request_duration_seconds Latency
# TYPE http_request_duration_seconds histogram
http_request_duration_seconds_bucket{route="/",le="0.005"} 0
http_request_duration_seconds_bucket{route="/",le="0.01"} 0
http_request_duration_seconds_bucket{route="/",le="0.025"} 1
...
http_request_duration_seconds_bucket{route="/",le="+Inf"} 1
http_request_duration_seconds_sum{route="/"} 0.012
http_request_duration_seconds_count{route="/"} 1
```

- Counters and histogram `_bucket`/`_count` render as unsigned integers; gauges (`i64`) as integers; `GaugeF64` and `_sum` as shortest round-trip `f64` (`ryu`-style via `{}`), `+Inf`/`-Inf`/`NaN` spelled exactly so.
- `HELP` text escapes `\` → `\\` and newline → `\n`. Label values escape `\`, `"` and newline.
- `le` is always the last label; bucket bounds are rendered with `{}` on the `f64` (`0.005`, `1`, `10`).
- Output ends with a single trailing newline. An empty registry renders `""`.
- `render_into` writes the same bytes without allocating the whole string.

## `/metrics` (feature `axum`)

| Property | Value |
|---|---|
| Route | `GET /metrics` (HEAD allowed by axum default) |
| Status | 200 always |
| `Content-Type` | `text/plain; version=0.0.4; charset=utf-8` |
| `Cache-Control` | `no-store` |
| Body | `registry.render()` |
| Tracing | path is in the default skip list of `mbr_telemetry::axum::trace_layer` |
| Other methods | 405 (axum default) |

`metrics_router(registry)` is `Router<S>` for any `S` so it merges into the app router: `app.merge(metrics_router(registry))`.

## Bridge (`mbr-telemetry` feature `metrics-text`)
`TextMetricsBridge::register(&registry, &meter)` creates observable instruments named after each family (without the `_total` suffix for counters, per OTel-Prometheus compatibility), with labels as attributes; histograms are exported as `_count`, `_sum`, `_bucket{le}` observable counters (research R11). Collection reads `registry.snapshot()`; it never mutates the registry.
