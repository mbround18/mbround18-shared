# Changelog

All notable changes to `mbr-metrics-text` are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- `Registry` with `counter`, `gauge`, `gauge_f64`, `histogram`, `register`, `snapshot`, `render`
  and `render_into`.
- `Counter`, `Gauge`, `GaugeF64`, `Histogram` with declared label bounds and lock-free handles
  (`with(&[..]) -> Result<Handle>`), plus `TypedCounter`, `TypedGauge`, `TypedHistogram` over a
  `LabelValue` enum with eager zero series.
- `Buckets::{latency, new, linear, exponential}`.
- `MetricsError` (`UnknownLabel`, `LabelArity`, `DuplicateName`, `InvalidName`, `InvalidBuckets`)
  with stable `code()` strings.
- Feature `axum`: `metrics_router` / `metrics_handler` serving `GET /metrics` with
  `Content-Type: text/plain; version=0.0.4; charset=utf-8` and `Cache-Control: no-store`.

### Migration notes: valheim-muninn `telemetry-core` (spec 004, T040)

Dry run against the `telemetry_core` call sites in `~/development/valheim-muninn`. The type
names `Registry`, `Counter`, `Gauge` and `Histogram` exist here under the same names, so
`use mbr_metrics_text::{Registry, Counter, Gauge, Histogram}` compiles, but the method shapes
differ on purpose and no `pub use` shim can paper over that:

| `telemetry_core`                                   | `mbr-metrics-text`                                                        |
| -------------------------------------------------- | ------------------------------------------------------------------------- |
| `registry.counter(name, help, keys) -> Counter`    | `registry.counter(name, help, bounds)? -> Arc<Counter>` (`Result`)        |
| `counter.inc(&["GET", "2xx"])` per call            | `counter.with(&["GET", "2xx"])?.inc()`; keep the handle on the hot path   |
| `Keys = Vec<(&str, Bounded)>`, `Bounded::new/closed` | `Bounds = &'static [(&'static str, &'static [&'static str])]`           |
| unknown value collapses to `OTHER` (`"other"`)     | unknown value is refused with `MetricsError::UnknownLabel`                |
| `Bounded::new(known, cap)` grows up to `cap`       | no runtime growth; declare every value or use `LabelValue`                |
| `registry.extend_known(key, values)`               | not provided                                                              |
| `registry.dropped() -> u64`                        | not provided (nothing is dropped; the call site gets the error instead)   |
| `gauge.set(values, f64)`                           | `Gauge` is `i64`; use `GaugeF64` for floats                               |
| `histogram(name, help, keys, &[f64])`              | `histogram(name, help, bounds, Buckets::new(&[..])?)`                     |
| `MetricSource::collect(now_unix_ms) -> MetricSet`  | `Registry::snapshot() -> Vec<Family>` (no timestamp)                      |
| `MetricSet::to_text()`                             | `Registry::render()` (identical escaping and float formatting)            |
| `Builder`, `Kind::Histogram { bounds }`            | implement `Collector` and emit `Sample`s; bounds live on the histogram    |
| `Event`, `AttrValue`, `TelemetrySink`, `RecordingSink`, `NoopSink`, `TelemetryInput`, `PluginIdentity`, `TelemetrySettings`, `Severity`, `SettingsError` | out of scope: event/plugin plumbing, not metrics |

Deliberate: the `OTHER` overflow bucket hides cardinality bugs behind a silently growing
`other` series, and per-call label slices are validated on every increment. The handle model
validates once and makes the hot path a single atomic add. Porting a call site means hoisting
the `with(..)` lookup to where the metric is created, or switching to a `LabelValue` enum.

[Unreleased]: https://github.com/mbround18/mbround18-shared/compare/HEAD
