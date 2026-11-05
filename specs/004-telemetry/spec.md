# Feature Specification: Telemetry and Text Metrics

**Feature Branch**: `004-telemetry`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-telemetry: single init(TelemetryConfig) -> Guard that never fails startup, traces+metrics+logs over OTLP HTTP or gRPC, standard OTEL_* env, service.version from build env, Json|Text log format, RUST_LOG/<PREFIX>_LOG filter, exporter-noise filter, W3C propagator, panic hook, safe Guard Drop, double-init guard, axum TraceLayer builder; mbr-metrics-text: bounded-label Prometheus text registry + /metrics handler; optional private-network endpoint guard"

**Research**: `docs/research/03-server-observability-patterns.md` §4 (Observability, 9 init implementations), §2 (TraceLayer), §8 (traceparent injection)

## Context

Nine services initialise OpenTelemetry nine different ways. slam `libs/telemetry` is the most complete: OTLP over HTTP for traces, metrics and logs (LogBridge), never fails init, honours `OTEL_TRACES_SAMPLER` and parses `OTEL_RESOURCE_ATTRIBUTES` through a testable `from_lookup`, installs the W3C propagator, filters exporter noise, and has a `Guard` whose `Drop` uses `block_in_place` and refuses on a current-thread runtime. nats-map `natsmap-telemetry` uses gRPC with an `AtomicBool` double-init guard and `TelemetryError`; finops `finops-telemetry` adds a private-network-only endpoint check and typed `SpanName`/`Attr`/`Counter`; fathom keel and depths carry two near-copies (256 and 343 lines) with JSON stderr, `KEEL_LOG` and `service.version` from build env; k8s-reaper `reaper-observability` has per-signal env gates and `LogFormat Json/Text`; viki's `shutdown()` is a no-op so spans are never flushed; bopomofo's four apps are byte-identical except for the tracer name; offroad, gh-audit and meili have fmt only; audit-mcp writes its own JSON-line stderr logger because stdout is reserved for MCP. The `Guard` + `Drop` + shutdown-providers pattern appears seven times. slam `libs/service/src/trace.rs` is the best `TraceLayer` (span name `"{METHOD} {route}"` from `MatchedPath`, `http.route`, status on response, traceparent extraction, fixed field list, no spans for `/healthz` `/readyz`, only when exporting) and is copied with variations in nats-map, bopomofo, viki, gh-audit, offroad and valheim. Metrics are split between prometheus_client (k8s-reaper), the prometheus crate (audit-mcp, meili) and valheim-muninn `telemetry-core`, a bounded-label-set, no-I/O registry rendering Prometheus text that valheim.boop.ninja already consumes as a git dependency. This feature delivers `mbr-telemetry` on the slam base with the other repos' improvements folded in, and `mbr-metrics-text` as the home of the valheim registry, so the next service initialises observability in one line and the constitution's "single place that initialises subscribers, OTLP export, propagation and shutdown" (Principle V) is literal.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service initialises observability in one line and never crashes doing it (Priority: P1)

A service author calls `let _guard = mbr_telemetry::init(TelemetryConfig::from_env("APP"));` at the top of `main`. With no collector configured they get formatted logs on stderr; with `OTEL_EXPORTER_OTLP_ENDPOINT` set they get traces, metrics and logs exported. A misconfigured endpoint logs a warning and falls back to logs-only; the process still starts.

**Why this priority**: Nine copies of this exist and two are broken (viki never flushes, bopomofo is duplicated four times). Everything else in the workspace emits `tracing` and relies on this being correct.

**Independent Test**: `init` with `TelemetryConfig::from_lookup(map)` for (a) empty map, (b) valid endpoint, (c) endpoint `not a url`; all three return a `Guard`, (c) emits one `warn!` and `guard.exporting() == false`.

**Acceptance Scenarios**:

1. **Given** no `OTEL_*` variables, **When** `init` runs, **Then** a `tracing_subscriber::fmt` layer is installed with `EnvFilter` from `APP_LOG`, then `RUST_LOG`, then `info`, and `Guard::exporting()` is `false`.
2. **Given** `OTEL_EXPORTER_OTLP_ENDPOINT=http://otel:4318` and `OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf`, **When** `init` runs, **Then** trace, metric and log providers are built with the HTTP exporter, resource carries `service.name`, `service.version`, `deployment.environment` and the parsed `OTEL_RESOURCE_ATTRIBUTES`, and the W3C `TraceContext` + `Baggage` propagator is set globally.
3. **Given** `OTEL_EXPORTER_OTLP_PROTOCOL=grpc`, **When** `init` runs, **Then** the tonic exporter is used on port 4317 by default.
4. **Given** an endpoint that fails to parse, **When** `init` runs, **Then** one `warn!` names the variable and the error, the fmt layer is still installed and the function returns `Guard` without panicking.
5. **Given** `init` is called a second time in the same process, **When** it runs, **Then** it returns a no-op `Guard`, logs `warn!("telemetry already initialised")` and does not install a second subscriber.

---

### User Story 2 - Spans and logs flush on shutdown without deadlocking (Priority: P1)

A service exits after SIGTERM. Dropping the `Guard` flushes pending spans, metrics and logs within a bounded time on a multi-thread runtime, and on a current-thread runtime it logs that it cannot flush synchronously and points to `Guard::shutdown().await` instead of hanging.

**Why this priority**: viki loses every span today; a flush that deadlocks is worse than none. The slam behaviour is the only one proven in production.

**Independent Test**: Under `#[tokio::test(flavor = "multi_thread")]` drop the guard with an in-memory exporter and assert spans arrived; under `#[tokio::test]` (current-thread) drop it and assert a `warn!` and no hang (test completes under 1 s).

**Acceptance Scenarios**:

1. **Given** a multi-thread runtime and exporting enabled, **When** the `Guard` is dropped, **Then** `block_in_place` runs provider shutdown with a 5 s cap and all buffered spans reach the exporter.
2. **Given** a current-thread runtime, **When** the `Guard` is dropped, **Then** no blocking call is made, a `warn!` explains, and the process continues to exit.
3. **Given** `guard.shutdown().await` is called explicitly, **When** it returns, **Then** `Drop` is a no-op and no double shutdown occurs.
4. **Given** a panic anywhere in the process, **When** the installed panic hook runs, **Then** an `error!` event with `panic.message`, `panic.file`, `panic.line` is emitted through the subscriber before the default hook prints.

---

### User Story 3 - HTTP requests get correctly named spans (Priority: P1)

A service author adds `.layer(mbr_telemetry::axum::trace_layer())` and every request produces one span named `GET /users/{id}` with OpenTelemetry HTTP semantic attributes, continuing the trace from an incoming `traceparent` header, with no spans for probe paths and no layer cost at all when nothing is exporting.

**Why this priority**: Span naming from `MatchedPath` is what makes traces aggregatable; the research found six variants. Adopted by `mbr-server` in feature 005.

**Independent Test**: Route `/users/{id}` with an in-memory exporter; `GET /users/42` yields a span named `GET /users/{id}` with `http.route=/users/{id}`, `http.response.status_code=200`, `url.path=/users/42`; `GET /healthz` yields none.

**Acceptance Scenarios**:

1. **Given** the layer and an exporting `Guard`, **When** a request matches a route, **Then** the span name is `"{METHOD} {route}"` and the fields `http.request.method`, `http.route`, `url.path`, `url.query` (omitted when empty), `user_agent.original`, `client.address`, `network.protocol.version` are recorded on start.
2. **Given** the response, **When** it completes, **Then** `http.response.status_code` is recorded, 5xx sets `otel.status_code=ERROR`, and `latency_ms` is recorded; 4xx is not an error.
3. **Given** an incoming `traceparent` header, **When** the span is created, **Then** its parent is the remote context (`tracing_opentelemetry::OpenTelemetrySpanExt::set_parent`).
4. **Given** a request to `/healthz`, `/readyz`, `/health/live`, `/health/ready` or `/metrics`, **When** the layer runs, **Then** no span is created; the skip list is extensible via `trace_layer().skip_paths([..])`.
5. **Given** `Guard::exporting() == false`, **When** `trace_layer()` is built, **Then** it still creates `INFO` spans for fmt logging but records only the fixed field list (bopomofo path-only concern: OAuth codes in queries are never recorded; `url.query` is redacted to `[redacted]` for a configurable key list, default `code`, `state`, `token`).
6. **Given** a route with no `MatchedPath` (404 fallback), **When** the span is created, **Then** its name is `"{METHOD} unmatched"` so cardinality stays bounded.

---

### User Story 4 - Library crate exposes Prometheus text without taking an I/O dependency (Priority: P2)

A domain crate (valheim-muninn today) defines counters, gauges and histograms with a fixed, declared label set and renders them as Prometheus text; the server mounts `/metrics` on top. No exporter, no HTTP, no global registry in the core.

**Why this priority**: valheim.boop.ninja already consumes this cross-repo via a git dependency, so moving it here is adoption with no redesign. Independent of OTLP.

**Independent Test**: A `Registry` with `Counter::new("requests_total", &["method","status"])`, two increments, renders text equal to a snapshot; `Registry` is `Send + Sync` and has no tokio or hyper dependency.

**Acceptance Scenarios**:

1. **Given** a `Counter` with labels `["method","status"]`, **When** `.with(&["GET","200"]).inc()` is called and a label value outside the declared bound set is used, **Then** the second call is rejected at compile time or returns `Err(MetricsError::UnknownLabel)` depending on constructor, keeping cardinality bounded.
2. **Given** a populated `Registry`, **When** `render()` is called, **Then** output is valid Prometheus text exposition (`# TYPE`, `# HELP`, sorted series) with `Content-Type: text/plain; version=0.0.4`.
3. **Given** feature `axum`, **When** `metrics_router(registry)` is mounted, **Then** `GET /metrics` returns the rendered text and is excluded from tracing spans.
4. **Given** `mbr-telemetry` with feature `metrics-text`, **When** both OTLP metrics and the text registry are in use, **Then** a `TextMetricsBridge` reads the registry into OTel instruments on each collect so the same numbers appear in both.

---

### User Story 5 - Operator ensures telemetry never leaks to the public internet (Priority: P3)

An operator enables a validation that refuses an OTLP endpoint outside private address space, so a misconfigured public collector URL fails `check-config` instead of shipping spans off-network.

**Why this priority**: finops has this and it is a one-function validation; valuable for the household/finance services, irrelevant to local dev. Opt-in.

**Independent Test**: `TelemetryConfig { endpoint: "https://collector.example.com", require_private_endpoint: true }.validate()` returns `Err(TelemetryError::PublicEndpoint)`; `http://10.0.0.5:4317` passes; a hostname is resolved via injectable resolver in tests.

**Acceptance Scenarios**:

1. **Given** `APP_OTEL_REQUIRE_PRIVATE=true` and an endpoint with a public IP literal, **When** `validate()` runs, **Then** the error names the address and the flag.
2. **Given** the flag and an endpoint with a hostname, **When** `validate()` runs, **Then** every resolved address must be private (RFC 1918, link-local, loopback, ULA); `localhost` passes.

---

### Edge Cases

- `OTEL_SERVICE_NAME` unset: fall back to `TelemetryConfig.service_name` (crate name from `CARGO_PKG_NAME` via the `from_env(prefix)` caller) and warn.
- `OTEL_RESOURCE_ATTRIBUTES` malformed (`k=v,bad,k2=v2`): valid pairs kept, malformed entry warned, percent-decoding applied per spec.
- `OTEL_TRACES_SAMPLER=parentbased_traceidratio` with `OTEL_TRACES_SAMPLER_ARG` missing: default ratio 1.0 and warn.
- Exporter errors at runtime (collector down): the opentelemetry SDK's own `error!` logs are filtered to `warn` once per minute, never to the exported log pipeline (feedback loop).
- Stdout reserved for a protocol (MCP servers): `LogFormat::Json` writes to stderr always; a `LogSink::Stderr | Stdout | Writer(Box<dyn MakeWriter>)` is configurable, default stderr.
- `init` called from a test without a runtime: the OTLP batch processors require tokio; when no runtime is detected, exporting is disabled with a `warn!` and fmt still works.
- Metrics registry label value with `"`, `\n` or `\\`: escaped per exposition format.
- Histogram buckets: fixed at construction; default latency buckets `[0.005 .. 10]` seconds.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Crate `mbr-telemetry` MUST expose `TelemetryConfig { service_name, service_version, environment, endpoint: Option<Url>, protocol: Protocol::{HttpProtobuf, Grpc}, log_format: LogFormat::{Json, Text}, log_filter: Option<String>, log_sink, sampler: Option<String>, sampler_arg, resource_attributes: BTreeMap<String,String>, signals: Signals { traces, metrics, logs }, require_private_endpoint: bool }` with `Default`, a builder, `from_env(prefix) -> Self` and `from_lookup(prefix, &impl Lookup) -> Self` reusing `mbr_config::Lookup`.
- **FR-002**: `from_lookup` MUST read `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_PROTOCOL` (default `http/protobuf`), `OTEL_SERVICE_NAME`, `OTEL_RESOURCE_ATTRIBUTES`, `OTEL_TRACES_SAMPLER`, `OTEL_TRACES_SAMPLER_ARG`, `OTEL_SDK_DISABLED`, per-signal `OTEL_EXPORTER_OTLP_{TRACES,METRICS,LOGS}_ENDPOINT` overrides, and prefixed `<PREFIX>_LOG`, `<PREFIX>_LOG_FORMAT`, `<PREFIX>_OTEL_REQUIRE_PRIVATE`, `<PREFIX>_ENV`; `RUST_LOG` MUST be the fallback filter.
- **FR-003**: `service.version` MUST default to the adopting binary's version supplied through `TelemetryConfig::builder().service_version(env!("CARGO_PKG_VERSION"))`; the crate MUST document a `build.rs`-free pattern and MUST include `service.instance.id` (hostname or random UUID) and `telemetry.sdk.*` resource attributes.
- **FR-004**: `fn init(config: TelemetryConfig) -> Guard` MUST never return an error or panic: any failure to build an exporter or provider MUST degrade to the fmt layer with one `warn!`. A separate `fn try_init(config) -> Result<Guard, TelemetryError>` MUST expose the error for callers who want it. `TelemetryError` is `#[non_exhaustive]` thiserror with variants `Exporter`, `InvalidEndpoint`, `PublicEndpoint`, `AlreadyInitialised`, `NoRuntime`.
- **FR-005**: The subscriber MUST be composed of: `EnvFilter`; fmt layer (`Json` with flattened fields, `Text` with ANSI only when stderr is a TTY); `tracing_opentelemetry` layer when traces export; `opentelemetry_appender_tracing` layer when logs export; and a noise filter that lowers `opentelemetry*`, `hyper*`, `h2`, `tonic`, `reqwest`, `rustls` to `warn` unless the user's filter mentions them.
- **FR-006**: Propagation MUST install `TextMapCompositePropagator` of `TraceContextPropagator` and `BaggagePropagator` globally; the crate MUST export `inject(headers: &mut HeaderMap)` and `extract(&HeaderMap) -> Context` helpers usable by HTTP clients and tonic metadata (research §8).
- **FR-007**: `Guard` MUST hold the providers, be `#[must_use]`, implement `exporting() -> bool`, `async fn shutdown(self)`, and `Drop` that: on a multi-thread tokio runtime calls `block_in_place` with a 5 s timeout; on a current-thread runtime or no runtime emits a `warn!` and skips flushing; is idempotent after `shutdown()`.
- **FR-008**: Double initialisation MUST be prevented with a `static INIT: AtomicBool`; the second call returns `Guard::noop()` and warns (nats-map).
- **FR-009**: `init` MUST install a panic hook that emits `tracing::error!` with `panic.message`, `panic.file`, `panic.line`, `thread.name` and then calls the previous hook; it MUST be installed once.
- **FR-010**: Feature `axum` MUST provide `trace_layer() -> TraceLayerBuilder` with `.skip_paths(impl IntoIterator<Item=&str>)` (default `/healthz`, `/readyz`, `/health/live`, `/health/ready`, `/metrics`), `.redact_query_keys([..])` (default `code`, `state`, `token`, `access_token`), `.record_headers([..])` (default none), `.finish() -> TraceLayer<..>` producing spans as in User Story 3 using `tower_http::trace::TraceLayer` with custom `MakeSpan`, `OnResponse`, `OnFailure`; it MUST read `MatchedPath` for `http.route`.
- **FR-011**: Crate `mbr-metrics-text` MUST provide `Registry`, `Counter`, `Gauge`, `Histogram` with label names declared at construction and values bounded either by a `&'static [&'static str]` allow-list (`bounded_values`) or an enum implementing `LabelValue`; `render(&self) -> String` and `render_into(&self, &mut impl Write)`; `#![no_std]`-free but with zero async, I/O or HTTP dependencies in default features; API compatible with valheim-muninn `telemetry-core` so valheim.boop.ninja migrates by changing the dependency line and `use` path.
- **FR-012**: `mbr-metrics-text` feature `axum` MUST provide `metrics_router(Arc<Registry>) -> Router<S>` serving `GET /metrics` with `text/plain; version=0.0.4; charset=utf-8` and `Cache-Control: no-store`.
- **FR-013**: `mbr-telemetry` feature `metrics-text` MUST provide `TextMetricsBridge::register(&Registry, &Meter)` creating observable OTel instruments that read the registry at collection time.
- **FR-014**: `TelemetryConfig::validate()` MUST, when `require_private_endpoint`, resolve the endpoint host through an injectable `Resolver` trait (default `std::net::ToSocketAddrs`) and reject any non-private address; `mbr-config`'s `check-config` MUST be able to call it via the `Validate` trait.
- **FR-015**: Default features: `fmt` only. Features: `otlp-http`, `otlp-grpc` (mutually enabling the exporters; both may be on, chosen at runtime by `protocol`), `axum`, `metrics-text`, `json` (serde_json fmt). `opentelemetry` crates MUST be optional dependencies so a CLI with no collector compiles only `tracing-subscriber`.
- **FR-016**: Every public item MUST carry stable `tracing` target names (`mbr_telemetry::init`, `mbr_telemetry::shutdown`) and the crate MUST ship a testing module `mbr_telemetry::testing::in_memory()` returning a `Guard` plus `SpanSink`/`LogSink` handles for asserting exported data in tests.
- **FR-017**: Both crates MUST be `#![forbid(unsafe_code)]`, ship `llms.md`, a compiling doctest wiring example, and `docs/guides/telemetry.md` listing every env var in FR-002 with defaults.

### Key Entities

- **TelemetryConfig**: everything `init` needs; built from env/lookup, builder or `mbr_config::OtelArgs`.
- **Guard**: owned handle to installed providers; the only way to flush and the thing that makes shutdown safe.
- **TraceLayerBuilder**: the axum/tower span policy: naming, skip list, redaction, recorded fields.
- **Registry / Counter / Gauge / Histogram**: bounded-label text metrics with no I/O.
- **Propagation helpers**: `inject`/`extract` for outbound clients and gRPC metadata.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: bopomofo (4 apps), fathom keel and depths, nats-map, finops, k8s-reaper and viki can replace their telemetry modules with `mbr_telemetry::init`, deleting at least 1,500 lines across the nine implementations, with no change to the collector configuration.
- **SC-002**: viki's spans are visible in the collector after a SIGTERM restart (currently zero), verified by the example service's shutdown integration test with the in-memory exporter.
- **SC-003**: Span names for the example service are exactly `"{METHOD} {route}"` for 100% of matched routes, and probe paths produce zero spans under load.
- **SC-004**: `init` with an unreachable or malformed endpoint never prevents startup: an integration test runs the example service with `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:1` and asserts `/healthz` answers.
- **SC-005**: valheim.boop.ninja migrates to `mbr-metrics-text` with a diff limited to `Cargo.toml` and `use` lines.

## Assumptions

- slam `libs/telemetry` semantics are the baseline wherever repos disagree; nats-map's double-init guard, k8s-reaper's `LogFormat`, fathom's `service.version`, finops' private-endpoint check and bopomofo's query redaction are folded in as described.
- opentelemetry-rust 0.30-series APIs (`SdkTracerProvider`, `SdkMeterProvider`, `SdkLoggerProvider`, `opentelemetry-appender-tracing`) are the target; the exact pins are decided in the plan.
- Logs export uses the OTel log bridge from `tracing` events; there is no separate logging API for adopters.
- Metrics over OTLP use the periodic reader with default 60 s interval; adopters needing scrape-style metrics use `mbr-metrics-text`.
- The hardening layer stack (request id, body limits, timeouts, security headers) is feature 005; this spec only owns the trace layer because its correctness depends on exporter state.
- `mbr-metrics-text` is a separate crate rather than a feature of `mbr-telemetry` because valheim.boop.ninja needs it without any `tracing-subscriber` or OTel dependency; this is the documented justification required by the constitution.
