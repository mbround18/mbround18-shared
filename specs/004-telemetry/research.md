# Research: Telemetry and Text Metrics

Versions were checked against crates.io on 2026-11-05 (`cargo info`). Where the spec left room, the decision below is the explicit assumption.

## R1. OpenTelemetry version set
- **Decision**: `opentelemetry 0.33.1`, `opentelemetry_sdk 0.33.1`, `opentelemetry-otlp 0.33.1`, `opentelemetry-appender-tracing 0.33.1`, `opentelemetry-semantic-conventions 0.33.1`, `opentelemetry-http 0.33.1`, `tracing-opentelemetry 0.34.0`. Pinned together in `[workspace.dependencies]` with a comment that they move as one set; renovate groups them.
- **Rationale**: Latest published set; `tracing-opentelemetry 0.34` is the release that targets `opentelemetry 0.33`. The spec assumed the 0.30 series and deferred the exact pin to the plan; 0.33 keeps the same provider API (`SdkTracerProvider`, `shutdown_with_timeout`).
- **Alternatives**: 0.31 set (the floor named in the brief) — no reason to start two minors behind when the API is unchanged.

## R2. Transports and HTTP client
- **Decision**: `otlp-http` enables `opentelemetry-otlp/http-proto` + `reqwest-client` + `reqwest-rustls`; `otlp-grpc` enables `grpc-tonic` + `tls-webpki-roots`. Both may be enabled; `TelemetryConfig.protocol` picks at runtime. Default HTTP endpoint `http://localhost:4318` with per-signal suffixes `/v1/traces`, `/v1/metrics`, `/v1/logs`; default gRPC endpoint `http://localhost:4317`.
- **Rationale**: Matches the OTel spec defaults and the two transports in use (slam HTTP, nats-map/finops gRPC). rustls-only clients satisfy 001's `deny.toml` ban on openssl/native-tls.
- **Alternatives**: `hyper-client` exporter feature (fewer deps but requires wiring our own connector and TLS; revisit if reqwest weight matters); `reqwest-blocking-client` (spawns a thread, would let a runtime-less process export — rejected: spec says no runtime → no export).

## R3. Runtime detection and Guard drop
- **Decision**: At `init`, `tokio::runtime::Handle::try_current()`; `Err` → `TelemetryError::NoRuntime`, exporting disabled, fmt installed, one `warn!`. `Guard::drop`: if `Handle::try_current()` is `Ok` and `runtime_flavor() == MultiThread` → `tokio::task::block_in_place(|| providers.shutdown_with_timeout(5s))`; if `CurrentThread` or no runtime → `warn!(target: "mbr_telemetry::shutdown", "cannot flush synchronously; call Guard::shutdown().await")` and skip. `Guard::shutdown(self).await` runs the same shutdown inside `tokio::task::spawn_blocking` and sets `flushed = true` so `Drop` is a no-op.
- **Rationale**: slam behaviour, the only one proven in production; `block_in_place` panics on a current-thread runtime, which is the deadlock/hang the spec forbids.
- **Alternatives**: `futures::executor::block_on` in Drop (deadlocks when the batch processor needs the same runtime); spawning a dedicated runtime for shutdown (works but doubles threads at exit; not needed).

## R4. Logs bridge and feedback loop
- **Decision**: `opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge` added when `signals.logs` and an exporter exists, wrapped in `filter_fn(|m| !m.target().starts_with("opentelemetry") && !m.target().starts_with("mbr_telemetry::noise"))`.
- **Rationale**: The SDK's own `internal-logs` emit through `tracing`; shipping them back through the OTLP log pipeline is the feedback loop the spec's edge case names.
- **Alternatives**: Disabling `internal-logs` on the SDK (loses exporter diagnostics entirely).

## R5. Exporter noise throttle
- **Decision**: Two mechanisms. (a) Static directives appended to the `EnvFilter` when the user's filter does not mention the target: `opentelemetry=warn,opentelemetry_sdk=warn,opentelemetry_otlp=warn,hyper=warn,hyper_util=warn,h2=warn,tonic=warn,reqwest=warn,rustls=warn`. (b) `noise::OtelNoiseLayer`, a `tracing_subscriber::Layer` placed around the fmt layer that lets through at most one `warn`/`error` event per target per 60 s (`Mutex<BTreeMap<&'static str, Instant>>`, `Clock` from `mbr-testkit` injected, `SystemClock` default) and counts the suppressed ones in the next emitted event (`suppressed = N`).
- **Rationale**: A collector outage must not turn stderr into a firehose; counting suppressed events keeps the signal honest.
- **Alternatives**: `tracing-subscriber`'s `Targets` alone (no rate limiting); `tracing_throttle`-style external crates (none maintained against 0.3).

## R6. Panic hook
- **Decision**: `std::panic::take_hook()` once (guarded by `std::sync::Once`), install a hook that emits `tracing::error!(target: "mbr_telemetry::panic", panic.message, panic.file, panic.line, thread.name)` then calls the previous hook. Message via `PanicHookInfo::payload().downcast_ref::<&str>()`/`String`.
- **Rationale**: slam/fathom pattern; chaining preserves the default stderr backtrace printing.

## R7. Trace layer construction
- **Decision**: `tower_http::trace::TraceLayer::new_for_http()` with custom `MbrMakeSpan`, `MbrOnResponse`, `MbrOnFailure`, and `DefaultOnRequest`/`DefaultOnBodyChunk`/`DefaultOnEos` disabled (`()`-like no-op impls), classifier `ServerErrorsAsFailures` (5xx only, so 4xx is not an error). Skipped paths return `tracing::Span::none()` from `MakeSpan`, which tower-http accepts and which costs one `HashSet<String>` probe. Span is `INFO` level, name from `MatchedPath` (`"{METHOD} {route}"`) or `"{METHOD} unmatched"`; fields declared up-front with `Empty` placeholders for the response-time values (`http.response.status_code`, `otel.status_code`, `latency_ms`).
- **Rationale**: slam `trace.rs` is the best of six variants; `Span::none()` is the cheapest skip. Declaring fields up-front is required by `tracing` for later `record()`.
- **Alternatives**: Hand-written tower `Layer`/`Service` (more code, same result); `axum-tracing-opentelemetry` crate (different naming conventions, extra dependency).

## R8. Parent extraction without a global "exporting" flag
- **Decision**: When compiled with `otlp-http` or `otlp-grpc`, `MakeSpan` always calls `tracing_opentelemetry::OpenTelemetrySpanExt::set_parent(&span, extract(headers))`; without those features the call is compiled out. `set_parent` is a no-op when no OTel layer is registered, so no runtime flag is needed for correctness. `mbr_telemetry::is_exporting()` (a `static AtomicBool` set by `init`) stays informational for adopters.
- **Rationale**: Avoids a global that tests would have to reset; keeps the `set_default`-scoped test subscribers (R14) correct.

## R9. Resource attributes
- **Decision**: `service.name` (config, default `OTEL_SERVICE_NAME` → `TelemetryConfig.service_name` → warn + `"unknown_service"`), `service.version` (builder; adopters pass `env!("CARGO_PKG_VERSION")`), `deployment.environment.name` (`<PREFIX>_ENV`, default `development`; the legacy `deployment.environment` key is also set for dashboards), `service.instance.id` (`OTEL_SERVICE_INSTANCE_ID` → `HOSTNAME` → `uuid::Uuid::new_v4()`), `telemetry.sdk.{name,language,version}` (SDK defaults), then `OTEL_RESOURCE_ATTRIBUTES` pairs (percent-decoded, malformed entries warned and dropped, explicit keys win over the generic list).
- **Rationale**: fathom's `service.version`, slam's testable resource parsing, k8s `HOSTNAME` is the pod name.

## R10. Metrics registry design
- **Decision**: `Registry` holds `Vec<Arc<dyn Collector>>`; metric families are created with a `&'static str` name/help and `&'static [&'static str]` label names. Two cardinality-bounding constructors: `Counter::bounded(name, help, &[("method", &["GET","POST"]), ("status", &["2xx","4xx","5xx"])])` whose `with(&[&str]) -> Result<CounterHandle, MetricsError>` rejects undeclared values, and `TypedCounter::<L: LabelValue>::new(name, help)` whose `with(L)` is infallible (enum = compile-time bound). `Counter::unlabelled(name, help)`. Series are stored lazily in `RwLock<BTreeMap<Vec<&'static str>, Arc<AtomicU64>>>` keyed by the declared values so render order is deterministic. Gauges are `AtomicI64` (`set/inc/dec/add`) plus `GaugeF64` via `AtomicU64` bit casts. Histograms have fixed buckets (`Buckets::latency()` = `[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10]`), per-bucket `AtomicU64`, `sum` as f64 bits, `count`. No dependencies in default features.
- **Rationale**: Mirrors valheim-muninn `telemetry-core` (bounded label sets, no I/O, text rendering) while making the two bounding strategies the spec names explicit.
- **Assumption**: The valheim `telemetry-core` source was not available while planning; FR-011's "API compatible" is interpreted as: same type names (`Registry`, `Counter`, `Gauge`, `Histogram`), same `render()`/`render_into()` entry points, `with(&[..])` handles. T-task "migration dry run" in tasks.md diffs against valheim before the crate is tagged; any naming mismatch is fixed on our side.
- **Alternatives**: `prometheus-client` (OpenMetrics, pulls `parking_lot`/`dtoa`, unbounded label types) and `prometheus` (protobuf, global registry) — both rejected by the spec's zero-I/O and bounded-label requirements.

## R11. OTel bridge for text metrics
- **Decision**: `TextMetricsBridge::register(&Arc<Registry>, &Meter)` creates one observable instrument per family: counters → `u64_observable_counter`, gauges → `i64_observable_gauge`/`f64_observable_gauge`, histograms → `u64_observable_counter` for `_count`, `f64_observable_counter` for `_sum` and `u64_observable_counter` `_bucket` with attribute `le` (OTel has no observable histogram). Callbacks read the registry snapshot at collection time.
- **Rationale**: Same numbers in both pipelines without double counting; documented limitation that OTLP histograms arrive as cumulative bucket counters.

## R12. Private endpoint validation
- **Decision**: `trait Resolver: Send + Sync { fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>>; }` with `StdResolver` (`ToSocketAddrs`) default; `is_private(IpAddr)` accepts IPv4 `is_private()`, `is_loopback()`, `is_link_local()`, CGNAT `100.64.0.0/10`, IPv6 `is_loopback()`, `is_unique_local()`, `is_unicast_link_local()`, and IPv4-mapped IPv6 of the above. `validate()` runs only when `require_private_endpoint`; an IP literal host skips resolution; `localhost` resolves to loopback and passes.
- **Rationale**: finops behaviour; std has every predicate needed (no `ipnet` dependency here).

## R13. `Lookup` and `OtelArgs` dependency direction
- **Decision**: `mbr-telemetry` depends on `mbr-config` (default features, for `Lookup`). The `From<mbr_config::OtelArgs> for TelemetryConfig` impl lives in `mbr-telemetry` behind feature `config-clap` (enables `mbr-config/clap`). 002's FR-009 feature `telemetry` on `mbr-config` would create a cargo dependency cycle (`mbr-config → mbr-telemetry → mbr-config`), which Cargo rejects even behind features; 002 should drop that feature and point adopters at `mbr-telemetry/config-clap`.
- **Rationale**: Cargo forbids cycles; the conversion needs `TelemetryConfig`, so it must live with it.
- **Follow-up**: Noted for the 002 plan (not edited here).

## R14. Test isolation
- **Decision**: `testing::in_memory() -> TestTelemetry { guard: Guard, spans: SpanSink, logs: LogSink }` builds the same layer stack as `init` but installs it with `tracing::subscriber::set_default` (scoped `DefaultGuard` held inside `Guard`) and a per-test `SdkTracerProvider` using `InMemorySpanExporter`/`InMemoryLogExporter` with a `SimpleSpanProcessor` (synchronous, so no flush race). It does not touch `INIT`. The global propagator is set idempotently. Integration tests that must exercise the real global `init` path (double-init, panic hook) run in their own test binaries (`tests/init_never_fails.rs`, `tests/panic_hook.rs`) so one process = one global subscriber.
- **Rationale**: Constitution IV (deterministic, no sleeps) and the process-global nature of `set_global_default`.

## R15. Log sink and TTY detection
- **Decision**: `LogSink::{Stderr, Stdout, Writer(Arc<dyn Fn() -> Box<dyn Write + Send> + Send + Sync>)}` default `Stderr`; `LogFormat::Text` uses ANSI only when `std::io::stderr().is_terminal()` (or stdout respectively); `LogFormat::Json` uses `tracing_subscriber::fmt::format::Json` with `flatten_event(true)`, `with_current_span(true)`, `with_span_list(false)` behind the `json` cargo feature. Without `json` compiled in, requesting `Json` logs a `warn!` and falls back to `Text`.
- **Rationale**: MCP servers reserve stdout (audit-mcp); k8s-reaper's `LogFormat`.

## R16. Sampler parsing
- **Decision**: `OTEL_TRACES_SAMPLER` ∈ `always_on | always_off | traceidratio | parentbased_always_on | parentbased_always_off | parentbased_traceidratio`; `OTEL_TRACES_SAMPLER_ARG` parsed as `f64` in `[0,1]`, default `1.0` with `warn!` when missing for ratio samplers; unknown sampler → `warn!` and `parentbased_always_on`. `OTEL_SDK_DISABLED=true` → `signals` all false, fmt only.

## R17. Header recording and client address
- **Decision**: `client.address` comes from `ConnectInfo<SocketAddr>` only. Trusting `X-Forwarded-For` / `Forwarded` is opt-in via `TraceLayerBuilder::trust_forwarded_headers(true)` (reads the left-most `X-Forwarded-For` entry). `record_headers([..])` records only the listed header names (lower-cased, prefixed `http.request.header.`), never `authorization`/`cookie` even if listed (rejected at build with `debug_assert!` + skipped).
- **Rationale**: Hardened default; spoofable headers must be opted into behind a trusted proxy.
