## Purpose
Prometheus text-format metrics registry with declared label values and a single dependency (`thiserror`). `Registry::counter/gauge/gauge_f64/histogram(name, help, bounds, ..)` create families whose label values are listed up front; `with(&[values])` returns a lock-free handle or `MetricsError::UnknownLabel`, so cardinality is bounded by construction. `render()` / `render_into()` emit the exposition format deterministically (registration order, sorted series, escaped help and labels); `snapshot()` returns the same data structurally for bridges. `TypedCounter<L: LabelValue>` and friends give compile-time bounds and eager zero series.

## When not to use
- Do not use for OTLP push metrics with free-form attributes; use the OTel meter through `mbr-telemetry` directly. Use the `metrics-text` bridge there only to expose an existing registry.
- Do not put user-controlled strings into label values; every value must be declared, so there is no API for it.
- Do not register the same family in two registries; each `Registry` owns its names (`DuplicateName`).

## Features
- `axum`: `mbr_metrics_text::axum::{metrics_router, metrics_handler, CONTENT_TYPE}` serving `GET /metrics` as `text/plain; version=0.0.4; charset=utf-8` with `Cache-Control: no-store`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| (none) | | The crate reads no environment; mount `/metrics` and point Prometheus or the collector's `prometheus` receiver at it. |

## Wiring example
```rust
use std::sync::Arc;
use mbr_metrics_text::{Buckets, Registry};
use mbr_metrics_text::axum::metrics_router;

let registry = Arc::new(Registry::new());
let requests = registry.counter(
    "http_requests_total", "HTTP requests",
    &[("method", &["GET", "POST"]), ("status", &["2xx", "4xx", "5xx"])],
)?;
let latency = registry.histogram(
    "http_request_duration_seconds", "Latency",
    &[("route", &["/", "/api"])], Buckets::latency(),
)?;
requests.with(&["GET", "2xx"])?.inc();
latency.with(&["/"])?.observe(0.012);
let app: axum::Router = axum::Router::new().merge(metrics_router(registry.clone()));
# Ok::<(), mbr_metrics_text::MetricsError>(())
```

## Test adapter
No fake is needed: `Registry::new()` is in-memory. Assert on `registry.render()` (exact text, stable ordering; use `insta` snapshots) or on `registry.snapshot()` (`Vec<Family>` with `Sample { suffix, labels, value }`). Handles are `Clone` and `Send + Sync`, so a test can hold one and read `handle.get()` after exercising the code under test. For the axum route, `mbr_testkit_http::get_bytes(&app, "/metrics")`.
