# Implementation Plan: Telemetry and Text Metrics

**Branch**: `004-telemetry` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/004-telemetry/spec.md`

## Summary

Two library crates. `mbr-telemetry` is the single place that installs the `tracing` subscriber, OTLP export (traces, metrics, logs) over HTTP/protobuf or gRPC, W3C propagation, the panic hook and a `Guard` whose `Drop` flushes safely on a multi-thread runtime and refuses to block on a current-thread one; `init` never fails startup, `try_init` surfaces the error. It also owns the axum/tower `TraceLayer` builder (span name `"{METHOD} {route}"`, OTel HTTP semantic attributes, probe-path skip list, query redaction). `mbr-metrics-text` is the home of the valheim-muninn `telemetry-core` bounded-label Prometheus text registry with zero async/I-O dependencies plus an optional axum `/metrics` router; an optional bridge mirrors the registry into OTel instruments. Technical approach: slam `libs/telemetry` semantics on the opentelemetry-rust 0.33 series with `tracing-opentelemetry 0.34`, all OTel crates optional behind `otlp-http` / `otlp-grpc`, fmt-only by default.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (workspace pin from 001)

**Primary Dependencies** (versions verified against crates.io on 2026-11-05; the OTel set MUST move together):

| Crate | Version | Feature gate | Why |
|---|---|---|---|
| `tracing` | 0.1 | always | span/event API |
| `tracing-subscriber` | 0.3 (`env-filter`, `fmt`, `json` optional) | always / `json` | EnvFilter, fmt layer, JSON fmt |
| `opentelemetry` | 0.33.1 | `otlp-http`/`otlp-grpc` | API, propagators, `Context` |
| `opentelemetry_sdk` | 0.33.1 (`rt-tokio`, `trace`, `metrics`, `logs`, `testing` in dev) | same | `SdkTracerProvider`, `SdkMeterProvider`, `SdkLoggerProvider`, in-memory exporters |
| `opentelemetry-otlp` | 0.33.1 (`http-proto`, `reqwest-client`, `reqwest-rustls` / `grpc-tonic`, `tls-webpki-roots`) | `otlp-http` / `otlp-grpc` | exporters |
| `opentelemetry-appender-tracing` | 0.33.1 | `otlp-*` | `tracing` → OTel logs bridge |
| `opentelemetry-semantic-conventions` | 0.33.1 | `otlp-*` and `axum` | attribute key constants |
| `opentelemetry-http` | 0.33.1 | `otlp-*` | `HeaderInjector`/`HeaderExtractor` for `inject`/`extract` |
| `tracing-opentelemetry` | 0.34.0 | `otlp-*` | tracing layer, `OpenTelemetrySpanExt::set_parent` |
| `tower-http` | 0.7 (`trace`) | `axum` | `TraceLayer` scaffold |
| `axum` | 0.8 | `axum` | `MatchedPath`, `ConnectInfo`, `Router` |
| `http` | 1 | `axum`, `otlp-*` | `HeaderMap` for `inject`/`extract` |
| `url` | 2.5 | always | endpoint parsing |
| `uuid` | 1 (`v4`) | `otlp-*` | `service.instance.id` fallback |
| `secrecy` | 0.10 | always | (no secrets today; headers for OTLP auth are `SecretString` when added) |
| `thiserror` | 2 | always | `TelemetryError`, `MetricsError` |
| `mbr-config` | workspace | always | `Lookup` trait (no features) |
| `mbr-errors` | workspace | `axum` | `RequestId` extension type read by the trace layer |
| `mbr-testkit` | workspace | always | `Clock` trait for the exporter-noise throttle |
| dev: `tokio` 1 (`rt-multi-thread`, `macros`), `mbr-testkit-http`, `insta` | | | |

`mbr-metrics-text` runtime dependencies: `thiserror` only; `axum` 0.8 + `http` behind feature `axum`.

**Storage**: N/A

**Testing**: `cargo test -p mbr-telemetry --all-features`, `cargo test -p mbr-metrics-text --all-features`; in-memory span/log exporters (`opentelemetry_sdk` `testing` feature) via `mbr_telemetry::testing::in_memory()`; `mbr-testkit-http` `oneshot` helpers for the trace layer; `insta` snapshots for Prometheus text; multi-thread vs current-thread runtime tests for `Guard::drop`.

**Target Platform**: Linux x86_64 servers and CLIs; `mbr-metrics-text` core must also build for `wasm32-unknown-unknown` (std only, no atomics beyond `AtomicU64`).

**Project Type**: library crates under `crates/`

**Performance Goals**: `trace_layer` adds < 10 µs p50 per request when not exporting; `Registry::render` for 1,000 series < 1 ms; `Guard::drop` bounded at 5 s.

**Constraints**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests; `init` never panics or errors; no `openssl`/`native-tls` anywhere in the tree (`deny.toml` from 001: reqwest and tonic MUST be built with rustls only); default features compile only `tracing-subscriber`; tests never touch process env or sleep.

**Scale/Scope**: two crates, ~2,500 lines including tests; replaces nine sibling implementations (SC-001).

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-telemetry` core (config, Guard, fmt) has no vendor SDK; OTLP HTTP and gRPC are optional transports behind `otlp-http`/`otlp-grpc`; axum glue behind `axum`. `mbr-metrics-text` core depends on nothing; axum router behind `axum`. The in-memory adapter is `testing::in_memory()` (in-memory span/log exporters). |
| II. Adoptable in one line | PASS | `let _guard = mbr_telemetry::init(TelemetryConfig::from_env("APP"));` works with zero env vars. `TelemetryConfig::builder().finish()` valid. `llms.md` + doctest per crate. |
| III. Modern Rust, strictly linted | PASS | edition 2024, MSRV 1.99.1, `forbid(unsafe_code)`, `#[non_exhaustive]` thiserror enums, optional deps behind features, runtime toggles (`protocol`, `signals`) are config not cargo features. |
| IV. Test-first & deterministic | PASS | Tests use `from_lookup(HashMap)`, in-memory exporters, injected `Clock` for the noise throttle, injected `Resolver` for the private-endpoint check, scoped `set_default` subscribers so tests do not fight over the global. |
| V. Observability & operability | PASS | This feature *is* the single telemetry entry point; honours all `OTEL_*` variables; probe paths excluded from spans. |
| Workspace layout | PASS | `crates/mbr-telemetry`, `crates/mbr-metrics-text`; guide at `docs/guides/telemetry.md`. |
| "New crate needs a documented reason" | PASS | `mbr-metrics-text` is separate because valheim.boop.ninja consumes it without `tracing-subscriber`/OTel (spec Assumptions, research R10). |

Post-design re-check: one cross-spec dependency cycle found and resolved (research R13: the `OtelArgs → TelemetryConfig` conversion lives in `mbr-telemetry`, not `mbr-config`). No constitution violations; Complexity Tracking empty.

## Phase 0: Research

See [research.md](research.md): OTel version set (R1), transport features and rustls-only HTTP clients (R2), runtime detection and Guard drop semantics (R3), log bridge and feedback-loop filter (R4), noise throttle (R5), panic hook (R6), trace layer construction and skip strategy (R7), `set_parent` without a global exporting flag (R8), resource attributes and instance id (R9), metrics registry design and bounded labels (R10), OTel bridge for histograms (R11), private-endpoint resolver (R12), `Lookup`/`OtelArgs` dependency direction (R13), test isolation (R14).

## Phase 1: Design

- [data-model.md](data-model.md): `TelemetryConfig` + builder, `Protocol`, `LogFormat`, `LogSink`, `Signals`, `Guard`, `TelemetryError`, `TraceLayerBuilder`, `Registry`/`Counter`/`Gauge`/`Histogram`/`LabelValue`, `MetricsError`, `TextMetricsBridge`, `Resolver`.
- Contracts: [contracts/env-vars.md](contracts/env-vars.md) (every variable, default, precedence), [contracts/trace-layer.md](contracts/trace-layer.md) (span name, fields, skip list, redaction, parent extraction), [contracts/metrics-text.md](contracts/metrics-text.md) (registry API, exposition format, `/metrics` wire behaviour).
- [quickstart.md](quickstart.md): adopter wiring.

## Project Structure

### Documentation (this feature)

```text
specs/004-telemetry/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── env-vars.md
│   ├── trace-layer.md
│   └── metrics-text.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/mbr-telemetry/
├── Cargo.toml                  # features: default=["fmt"], fmt, json, otlp-http, otlp-grpc, axum, metrics-text, config-clap
├── README.md                   # wiring example (same text as lib.rs doc header)
├── llms.md                     # six-section fragment (001 contract)
├── CHANGELOG.md                # Unreleased
├── src/
│   ├── lib.rs                  # forbid(unsafe_code), doc header doctest, re-exports, init/try_init
│   ├── config.rs               # TelemetryConfig, builder, Protocol, LogFormat, LogSink, Signals, from_lookup
│   ├── env.rs                  # OTEL_* / <PREFIX>_* parsing helpers, OTEL_RESOURCE_ATTRIBUTES decoder, sampler parse
│   ├── error.rs                # TelemetryError, Result alias
│   ├── guard.rs                # Guard, Providers, runtime detection, Drop, shutdown, INIT/EXPORTING statics
│   ├── subscriber.rs           # EnvFilter + fmt + otel layers composition, noise directives
│   ├── noise.rs                # OtelNoiseLayer: per-target once-per-minute throttle (Clock injected)
│   ├── panic_hook.rs           # install_panic_hook (Once), chained to previous hook
│   ├── resource.rs             # [otlp-*] Resource: service.*, deployment.environment, telemetry.sdk.*, instance id
│   ├── exporters.rs            # [otlp-*] build trace/metric/log providers for Protocol
│   ├── propagation.rs          # [otlp-*] composite propagator install, inject(), extract()
│   ├── private.rs              # Resolver trait, StdResolver, is_private(IpAddr), validate()
│   ├── axum.rs                 # [axum] trace_layer(), TraceLayerBuilder, MbrMakeSpan, MbrOnResponse, MbrOnFailure
│   ├── bridge.rs               # [metrics-text] TextMetricsBridge
│   └── testing.rs              # [otlp-*] in_memory(): scoped subscriber + InMemory exporters, SpanSink, LogSink
└── tests/
    ├── config_from_lookup.rs   # US1: env parsing, precedence, malformed values
    ├── init_never_fails.rs     # US1: empty / valid / malformed endpoint → Guard; double init
    ├── guard_shutdown.rs       # US2: multi-thread flush, current-thread warn, explicit shutdown, idempotent drop
    ├── panic_hook.rs           # US2: panic event fields via capture_logs
    ├── trace_layer.rs          # US3: span name/fields/skip/redact/parent via mbr-testkit-http oneshot
    ├── bridge.rs               # US4: registry numbers visible through OTel manual reader
    ├── private_endpoint.rs     # US5: Resolver fake, public vs private, localhost
    └── fixtures/otel_env.rs    # shared HashMap lookups

crates/mbr-metrics-text/
├── Cargo.toml                  # features: default=[], axum
├── README.md
├── llms.md
├── CHANGELOG.md
├── src/
│   ├── lib.rs                  # forbid(unsafe_code), doc header doctest, re-exports
│   ├── error.rs                # MetricsError, Result alias
│   ├── label.rs                # LabelNames, LabelValue trait, Bounds (allow-list), escape()
│   ├── registry.rs             # Registry: register/render/render_into, Collector trait
│   ├── counter.rs              # Counter, TypedCounter<L>, CounterHandle (AtomicU64)
│   ├── gauge.rs                # Gauge, TypedGauge<L> (AtomicI64 / f64 bits)
│   ├── histogram.rs            # Histogram, TypedHistogram<L>, Buckets (fixed), default latency buckets
│   ├── text.rs                 # exposition writer: # HELP, # TYPE, sorted series, escaping
│   └── axum.rs                 # [axum] metrics_router(Arc<Registry>)
└── tests/
    ├── render_snapshot.rs      # US4: insta snapshot of a populated registry
    ├── bounded_labels.rs       # US4: UnknownLabel, typed enum labels, escaping
    └── metrics_router.rs       # US4: GET /metrics headers/body via mbr-testkit-http

docs/guides/telemetry.md        # every env var from contracts/env-vars.md, log format, shutdown guidance
apps/example-service/            # 005 wires init + trace_layer; this feature only adds the dependency and `init` call
```

**Structure Decision**: two library crates under `crates/`, each self-contained with its own `llms.md`; the OTel-specific modules are compiled only under `otlp-http`/`otlp-grpc` so a fmt-only CLI pays for `tracing-subscriber` alone. Integration tests live in `tests/` and use `mbr-testkit-http` for HTTP surfaces.

## Complexity Tracking

None. (The second crate is justified in the Constitution Check and spec Assumptions.)
