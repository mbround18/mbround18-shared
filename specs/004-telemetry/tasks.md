# Tasks: Telemetry and Text Metrics

**Input**: Design documents from `/specs/004-telemetry/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/ (env-vars.md, trace-layer.md, metrics-text.md); features 001 (workspace, `make llms`), 002 (`mbr-config::Lookup`), 003 (`mbr-testkit::Clock`, `mbr-testkit-http`) implemented.

**Tests**: Requested by the spec (Constitution IV: test-first). Every test task is written first and MUST fail before its implementation task.

**Organization**: Tasks are grouped by user story. US1, US2, US3 are P1; US4 is P2 (independent crate, can run in parallel with US1–US3 after Phase 2); US5 is P3.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: US1 init never fails · US2 shutdown/panic hook · US3 trace layer · US4 metrics-text · US5 private endpoint
- Paths are repository-relative

## Path Conventions

- `crates/mbr-telemetry/src/*.rs`, `crates/mbr-telemetry/tests/*.rs`
- `crates/mbr-metrics-text/src/*.rs`, `crates/mbr-metrics-text/tests/*.rs`
- `docs/guides/telemetry.md`, `apps/example-service/`

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Crate skeletons, workspace dependency pins, feature matrix

- [x] T001 Add the OTel 0.33 set (research R1), `tracing-opentelemetry 0.34`, `tower-http 0.7`, `url 2.5`, `uuid 1`, `secrecy 0.10`, `insta` to `[workspace.dependencies]` in `Cargo.toml`; add `crates/mbr-telemetry` and `crates/mbr-metrics-text` to `[workspace.members]` (already covered by `crates/*` glob — verify)
- [x] T002 [P] Create `crates/mbr-metrics-text/Cargo.toml` (workspace-inherited package fields, `lints.workspace = true`, deps: `thiserror`; optional `axum`, `http`; features `default = []`, `axum = ["dep:axum", "dep:http"]`; dev-deps `insta`, `tokio`, `mbr-testkit-http`) and `src/lib.rs` with `#![forbid(unsafe_code)]`, crate docs placeholder, empty module list
- [x] T003 [P] Create `crates/mbr-telemetry/Cargo.toml` (deps: `tracing`, `tracing-subscriber` with `env-filter`+`fmt`, `url`, `thiserror`, `secrecy`, `mbr-config` (no features), `mbr-testkit`; optional: `opentelemetry`, `opentelemetry_sdk` (`rt-tokio`,`trace`,`metrics`,`logs`), `opentelemetry-otlp`, `opentelemetry-appender-tracing`, `opentelemetry-semantic-conventions`, `opentelemetry-http`, `tracing-opentelemetry`, `tokio`, `uuid`, `http`, `tower-http`, `axum`, `mbr-metrics-text`; features: `default = ["fmt"]`, `fmt = []`, `json = ["tracing-subscriber/json"]`, `otlp = [<all otel optional deps>, "dep:tokio", "dep:uuid", "dep:http"]` (private umbrella), `otlp-http = ["otlp", "opentelemetry-otlp/http-proto", "opentelemetry-otlp/reqwest-client", "opentelemetry-otlp/reqwest-rustls"]`, `otlp-grpc = ["otlp", "opentelemetry-otlp/grpc-tonic", "opentelemetry-otlp/tls-webpki-roots"]`, `axum = ["dep:axum", "dep:tower-http", "dep:http"]`, `metrics-text = ["dep:mbr-metrics-text", "otlp"]`, `config-clap = ["mbr-config/clap"]`; dev-deps: `tokio` (`rt-multi-thread`,`macros`), `opentelemetry_sdk/testing`, `mbr-testkit-http`, `insta`) and `src/lib.rs` with `#![forbid(unsafe_code)]`
- [x] T004 [P] Run `cargo deny check` after T003 to confirm no `openssl`/`native-tls` enters the tree via reqwest/tonic; adjust exporter features if it does

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Types every story depends on: config, error, env parsing

- [x] T005 [P] Write failing unit tests in `crates/mbr-telemetry/src/env.rs` (`#[cfg(test)]`) for: prefix normalisation (`app`/`APP_`/`APP`), `OTEL_RESOURCE_ATTRIBUTES` decoding (`k=v,bad,k2=v%202` → two pairs + one warn), sampler parse table (research R16), `Protocol`/`LogFormat` `FromStr`, bool parsing (`true`/`1`/`TRUE`)
- [x] T006 [P] Write failing test `crates/mbr-telemetry/tests/config_from_lookup.rs` covering every row of `contracts/env-vars.md` with a `HashMap<String,String>` lookup: defaults for empty map; `<P>_LOG` beats `RUST_LOG`; per-signal endpoint override; `OTEL_SDK_DISABLED` zeroes `signals`; invalid endpoint → `endpoint == None` and one `warn!` (via `mbr_testkit_http::capture_logs`); `OTEL_EXPORTER_OTLP_HEADERS` values are `SecretString` and `Debug` shows `[REDACTED]`; `builder().finish() == Default::default()`; `into_builder().service_version(..)` round-trips
- [x] T007 Implement `crates/mbr-telemetry/src/error.rs` (`TelemetryError` per data-model, `code()`, `Result` alias)
- [x] T008 Implement `crates/mbr-telemetry/src/config.rs` (`TelemetryConfig`, `Default`, `TelemetryConfigBuilder`, `into_builder`, `Protocol`, `LogFormat`, `LogSink`, `Signals`, `SignalEndpoints`, `exporting()`, `from_env`, `from_lookup`, `impl mbr_config::Validate` delegating to `validate()` — body of `validate` lands in US5, stub returns `Ok`) and `crates/mbr-telemetry/src/env.rs` (parsers from T005); T005 and T006 pass
- [x] T009 Add a unit test in `env.rs` that asserts `READ_KEYS` (the const slice of every key `from_lookup` touches) equals the variable column of `specs/004-telemetry/contracts/env-vars.md` parsed at test time (`include_str!` relative path), so the contract table and the code cannot drift

**Checkpoint**: `cargo test -p mbr-telemetry` (default features) green; config fully testable with no OTel compiled

---

## Phase 3: User Story 1 - Initialise observability in one line and never crash (Priority: P1) 🎯 MVP

**Goal**: `init(config) -> Guard` composes EnvFilter + fmt (+ OTel layers when exporting), installs propagator, degrades on any failure, blocks double init.

**Independent Test**: `tests/init_never_fails.rs` — empty map, valid endpoint, malformed endpoint all return a `Guard`; malformed emits one `warn!` and `exporting() == false`; second `init` returns noop + warn.

### Tests for User Story 1

- [x] T010 [P] [US1] Write failing `crates/mbr-telemetry/tests/init_never_fails.rs` (own binary; uses the real global `init` once): (a) `init(TelemetryConfig::default())` → `exporting() == false`; (b) second `init` → `Guard::noop()` semantics, `warn!("telemetry already initialised")` captured; (c) `try_init` after init → `Err(AlreadyInitialised)`
- [x] T011 [P] [US1] Write failing `crates/mbr-telemetry/tests/init_degrades.rs` (own binary, feature `otlp-http`): `TelemetryConfig { endpoint: Some("http://127.0.0.1:1"), .. }` → `Guard` returned, `exporting() == true` (exporter build succeeds; connection failures are runtime), process continues; with `protocol: Grpc` but only `otlp-http` compiled → `init` returns fmt-only `Guard` and `warn!` names `FeatureNotCompiled`; `try_init` returns that error
- [x] T012 [P] [US1] Write failing unit tests in `crates/mbr-telemetry/src/subscriber.rs` for the noise-directive merge: user filter `info` → appended `hyper=warn,...`; user filter `info,hyper=trace` → `hyper` not overridden
- [x] T013 [P] [US1] Write failing unit tests in `crates/mbr-telemetry/src/resource.rs` (feature `otlp`): resource contains `service.name`, `service.version`, `deployment.environment.name`, `service.instance.id` (from `HOSTNAME` lookup when present, UUID shape otherwise), `telemetry.sdk.language = rust`; `OTEL_RESOURCE_ATTRIBUTES` cannot override `service.name`

### Implementation for User Story 1

- [x] T014 [US1] Implement `crates/mbr-telemetry/src/subscriber.rs`: `build_filter(config) -> EnvFilter` with noise directives (research R5a), `fmt_layer(config)` (Text with `IsTerminal` ANSI detection, Json behind `json` feature with `flatten_event(true)`, `LogSink` writer selection), `compose(config, providers: Option<&Providers>) -> impl Subscriber` adding `tracing_opentelemetry::layer().with_tracer(..)` and the `OpenTelemetryTracingBridge` wrapped in the feedback-loop filter (research R4) when the respective provider exists
- [x] T015 [P] [US1] Implement `crates/mbr-telemetry/src/resource.rs` (feature `otlp`) per research R9 using `opentelemetry_semantic_conventions::resource::*` keys
- [x] T016 [P] [US1] Implement `crates/mbr-telemetry/src/exporters.rs` (feature `otlp`): `build_providers(config, resource) -> Result<Providers, TelemetryError>`; HTTP (`otlp-http`) and gRPC (`otlp-grpc`) branches, each `#[cfg]`-gated; `FeatureNotCompiled` when the requested protocol is not compiled; `BatchSpanProcessor` + sampler from config; `PeriodicReader` with `metrics_interval`; `BatchLogProcessor`; headers from `config.headers` exposed only at exporter construction
- [x] T017 [P] [US1] Implement `crates/mbr-telemetry/src/propagation.rs` (feature `otlp`): `install_propagator()` (idempotent `Once`, `TextMapCompositePropagator[TraceContext, Baggage]`), `inject`, `inject_context`, `extract`, `inject_metadata` (`otlp-grpc`) using `opentelemetry_http::{HeaderInjector, HeaderExtractor}`
- [x] T018 [US1] Implement `init`/`try_init` in `crates/mbr-telemetry/src/lib.rs` + `crates/mbr-telemetry/src/guard.rs` skeleton: `INIT` CAS → `AlreadyInitialised`; runtime detection (`Handle::try_current`, research R3) → `NoRuntime` disables export; `config.validate()`; build providers (errors → `Exporter`); compose subscriber; `tracing::subscriber::set_global_default`; set `EXPORTING`; `init` maps every `Err` except `AlreadyInitialised` to "fmt-only + one `warn!(target: "mbr_telemetry::init", error = %e)`" and `AlreadyInitialised` to `Guard::noop()` + warn. All T010–T013 pass
- [x] T019 [US1] Implement `From<mbr_config::OtelArgs> for TelemetryConfig` in `crates/mbr-telemetry/src/config.rs` behind `config-clap` with a unit test parsing `OtelArgs` via `clap::Parser::try_parse_from`

**Checkpoint**: `init` works fmt-only and with `otlp-http`/`otlp-grpc`; no panic paths (`cargo clippy -- -D clippy::unwrap_used -D clippy::expect_used` clean outside tests)

---

## Phase 4: User Story 2 - Spans and logs flush on shutdown without deadlocking (Priority: P1)

**Goal**: `Guard` drop/shutdown semantics (research R3), panic hook (R6), in-memory testing module (R14) so flush is provable.

**Independent Test**: `tests/guard_shutdown.rs` multi-thread drop delivers spans to the in-memory exporter; current-thread drop warns and completes < 1 s; explicit `shutdown().await` then drop is a no-op.

### Tests for User Story 2

- [x] T020 [P] [US2] Write failing `crates/mbr-telemetry/tests/guard_shutdown.rs` (feature `otlp-http`): uses `mbr_telemetry::testing::in_memory()`: (a) `#[tokio::test(flavor = "multi_thread")]` create a span, drop `guard`, `spans.finished()` contains it; (b) `#[tokio::test]` current-thread: drop → `warn!` with target `mbr_telemetry::shutdown` captured, test finishes (no sleep; assert via `tokio::time::timeout(1s)` wrapping a `spawn_blocking` of the drop); (c) `guard.shutdown().await` then drop → exactly one shutdown (count via `SpanSink::shutdown_calls()`); (d) `force_flush()` delivers spans without consuming the guard
- [x] T021 [P] [US2] Write failing `crates/mbr-telemetry/tests/panic_hook.rs` (own binary): `init(default)`; `std::panic::catch_unwind(|| panic!("boom"))` inside `capture_logs()`; assert one `error!` with `panic.message = "boom"`, `panic.file` ends with `panic_hook.rs`, `panic.line > 0`, `thread.name` present; call `init` again (noop) and confirm the hook is not installed twice (exactly one event per panic)
- [x] T022 [P] [US2] Write failing unit tests in `crates/mbr-telemetry/src/noise.rs`: with `FakeClock`, two `warn!` events for target `opentelemetry_sdk` within 60 s → one passes through; advance 61 s → next passes with `suppressed = 1`; events for other targets unaffected

### Implementation for User Story 2

- [x] T023 [US2] Implement `crates/mbr-telemetry/src/testing.rs` (feature `otlp`): `in_memory() -> TestTelemetry` with `InMemorySpanExporter` + `SimpleSpanProcessor`, `InMemoryLogExporter` + `SimpleLogProcessor`, scoped `set_default` subscriber held in `Guard.scoped`, `SpanSink`/`LogSink` wrappers, `shutdown_calls()` counter via a wrapping `SpanExporter`
- [x] T024 [US2] Complete `crates/mbr-telemetry/src/guard.rs`: `Providers::shutdown_with_timeout(Duration)` calling each provider's `shutdown_with_timeout`; `Guard::shutdown(self)` via `spawn_blocking`; `Guard::force_flush`; `Drop` per research R3 with `warn!(target: "mbr_telemetry::shutdown")`; `#[must_use]`; `noop()`; T020 passes
- [x] T025 [P] [US2] Implement `crates/mbr-telemetry/src/panic_hook.rs` (`install_panic_hook()` with `Once`, chained previous hook, fields per FR-009) and call it from `init`/`try_init`; T021 passes
- [x] T026 [P] [US2] Implement `crates/mbr-telemetry/src/noise.rs` (`OtelNoiseLayer<C: Clock>` per research R5b) and insert it in `subscriber::compose`; T022 passes

**Checkpoint**: viki-style span loss is impossible: dropping or awaiting the guard flushes; current-thread never hangs

---

## Phase 5: User Story 3 - HTTP requests get correctly named spans (Priority: P1)

**Goal**: `trace_layer()` builder producing the span described in `contracts/trace-layer.md`.

**Independent Test**: `tests/trace_layer.rs` drives an axum `Router` through `mbr_testkit_http::get_bytes` with `in_memory()` telemetry and asserts span names/fields.

### Tests for User Story 3

- [x] T027 [P] [US3] Write failing `crates/mbr-telemetry/tests/trace_layer.rs` (features `axum`,`otlp-http`) implementing the six test obligations in `contracts/trace-layer.md` plus: `also_skip` extends, `skip_paths` replaces, `record_headers(["x-request-id","authorization"])` records only `x-request-id`, `trust_forwarded_headers(true)` uses left-most XFF, `client.address` from `ConnectInfo` when `trust_forwarded_headers` is false even if XFF is present
- [x] T028 [P] [US3] Write failing unit tests in `crates/mbr-telemetry/src/axum.rs` for `redact_query("code=abc&foo=1&state=x", keys)` → `code=[redacted]&foo=1&state=[redacted]`, protocol version mapping, span name formatting (`GET /users/{id}`, `GET unmatched`)

### Implementation for User Story 3

- [x] T029 [US3] Implement `crates/mbr-telemetry/src/axum.rs`: `TraceLayerBuilder` with defaults from the contract, `Policy` (Arc-shared), `MbrMakeSpan` (skip → `Span::none()`, fields declared with `tracing::field::Empty`, `set_parent` under `#[cfg(feature = "otlp")]`), `MbrOnResponse` (status, latency, 5xx error, access-log event, `.access_log(bool)`), `MbrOnFailure`, `NoOp` impls for `OnRequest`/`OnBodyChunk`/`OnEos`, `HttpTraceLayer` alias, `finish()`; T027–T028 pass
- [x] T030 [US3] Record `request_id` from the `mbr_errors::RequestId(String)` request extension (003 owns the type; 005's request-id layer inserts it) in `MbrMakeSpan`; add `mbr-errors` (default features) as a dependency of the `axum` feature in `crates/mbr-telemetry/Cargo.toml`; extend `tests/trace_layer.rs` with a request carrying the extension and assert the field

**Checkpoint**: Span names are `"{METHOD} {route}"` for 100% of matched routes in the test router (SC-003)

---

## Phase 6: User Story 4 - Prometheus text registry without I/O (Priority: P2)

**Goal**: `mbr-metrics-text` core + `axum` router + `mbr-telemetry` bridge.

**Independent Test**: `tests/render_snapshot.rs` renders a populated registry equal to an `insta` snapshot; `tests/bounded_labels.rs` rejects undeclared values; `tests/metrics_router.rs` checks `/metrics` headers.

### Tests for User Story 4

- [x] T031 [P] [US4] Write failing `crates/mbr-metrics-text/tests/render_snapshot.rs`: registry with one bounded counter (two series), one unlabelled gauge, one `GaugeF64`, one histogram with `Buckets::latency()` and two observations; `insta::assert_snapshot!(registry.render())`; `render_into` equals `render`; empty registry renders `""`; two renders are byte-identical
- [x] T032 [P] [US4] Write failing `crates/mbr-metrics-text/tests/bounded_labels.rs`: `UnknownLabel` with correct `metric/label/value`; `LabelArity`; `DuplicateName`; `InvalidName` for `9bad` and `__reserved`; `InvalidBuckets` for unsorted/NaN; `TypedCounter<Method>` eager zero series and infallible `with`; label value escaping (`a"b\n\\`); `Registry` is `Send + Sync` (static assert)
- [x] T033 [P] [US4] Write failing `crates/mbr-metrics-text/tests/metrics_router.rs` (feature `axum`, via `mbr_testkit_http::get_bytes`): status 200, `Content-Type: text/plain; version=0.0.4; charset=utf-8`, `Cache-Control: no-store`, body equals `registry.render()`; `POST /metrics` → 405
- [x] T034 [P] [US4] Write failing `crates/mbr-telemetry/tests/bridge.rs` (features `metrics-text`,`otlp-http`): registry counter incremented 3 times; `SdkMeterProvider` with `ManualReader`; `TextMetricsBridge::register`; `reader.collect()` shows `http_requests{method="GET",status="2xx"} == 3`; histogram appears as `_count`/`_sum`/`_bucket`

### Implementation for User Story 4

- [x] T035 [P] [US4] Implement `crates/mbr-metrics-text/src/error.rs` (`MetricsError`, `code()`, `Result`) and `crates/mbr-metrics-text/src/label.rs` (`LabelNames`, `Bounds`, `LabelValue`, `validate_name`, `escape_label`, `escape_help`)
- [x] T036 [P] [US4] Implement `crates/mbr-metrics-text/src/counter.rs`, `gauge.rs` (incl. `GaugeF64`), `histogram.rs` (`Buckets::{new,latency,linear,exponential}`, `HistogramCell`, `observe_duration`) with the `Typed*` wrappers; all implement `Collector`
- [x] T037 [US4] Implement `crates/mbr-metrics-text/src/registry.rs` (`Registry`, `Collector`, `Kind`, `Family`, `Sample`, `SampleValue`, convenience constructors, `snapshot`) and `crates/mbr-metrics-text/src/text.rs` (exposition writer per `contracts/metrics-text.md`); T031–T032 pass; accept the insta snapshot after eyeballing it against the contract example
- [x] T038 [P] [US4] Implement `crates/mbr-metrics-text/src/axum.rs` (`metrics_router`, `metrics_handler`, `CONTENT_TYPE`); T033 passes
- [x] T039 [US4] Implement `crates/mbr-telemetry/src/bridge.rs` (`TextMetricsBridge` per research R11); T034 passes
- [x] T040 [US4] Migration dry run: clone valheim-muninn `telemetry-core` call sites (read-only, `~/development/valheim*`), list every public item they use, and confirm each exists under the same name in `mbr-metrics-text`; add shim aliases (`pub use`) for any mismatch; record the diff in `crates/mbr-metrics-text/CHANGELOG.md` under Unreleased

**Checkpoint**: valheim.boop.ninja could switch dependency + `use` path only (SC-005)

---

## Phase 7: User Story 5 - Telemetry never leaks to the public internet (Priority: P3)

**Goal**: `validate()` with `require_private_endpoint` rejects public addresses via an injectable resolver.

**Independent Test**: `tests/private_endpoint.rs` with a `FakeResolver` map.

### Tests for User Story 5

- [ ] T041 [P] [US5] Write failing `crates/mbr-telemetry/tests/private_endpoint.rs`: `https://collector.example.com` resolving to `93.184.216.34` → `Err(PublicEndpoint { host, address, flag: "APP_OTEL_REQUIRE_PRIVATE" })`; `http://10.0.0.5:4317` passes without resolving (resolver fake panics if called); hostname resolving to `[10.0.0.5, 8.8.8.8]` → error names `8.8.8.8`; `localhost` → fake returns `127.0.0.1` → passes; `fd00::1`, `169.254.1.1`, `100.64.0.1`, `::ffff:10.0.0.1` pass; flag false → never resolves; `impl mbr_config::Validate` maps to `ConfigError::Invalid { field: "endpoint", .. }`
- [ ] T042 [P] [US5] Write failing unit tests in `crates/mbr-telemetry/src/private.rs` for `is_private` over the full predicate table in research R12

### Implementation for User Story 5

- [ ] T043 [US5] Implement `crates/mbr-telemetry/src/private.rs` (`Resolver`, `StdResolver`, `is_private`, `check_endpoint(config, resolver)`) and wire `TelemetryConfig::validate`/`validate_with`; T041–T042 pass; `try_init` calls `validate()` before building exporters

**Checkpoint**: All five stories independently green; `cargo test -p mbr-telemetry --all-features` and `-p mbr-metrics-text --all-features` pass offline

---

## Phase 8: Polish & Cross-Cutting Concerns

- [ ] T044 [P] Write `crates/mbr-telemetry/README.md` and the `lib.rs` doc header with the quickstart wiring as a compiling doctest (`no_run` for the `init` call; `compile_fail`-free); same for `crates/mbr-metrics-text/README.md`/`lib.rs`
- [ ] T045 [P] Write `docs/guides/telemetry.md`: env var table copied from `contracts/env-vars.md`, log format choice, shutdown guidance (`shutdown().await` vs drop), current-thread caveat, private-endpoint flag, `/metrics` mounting, bridge limitations
- [ ] T046 [P] Add `mbr-telemetry` (features `otlp-http`, `axum`, `json`) to `apps/example-service/Cargo.toml` and the `init` + `shutdown().await` calls to `apps/example-service/src/main.rs` (router wiring arrives in 005); add integration test `apps/example-service/tests/telemetry_degrades.rs` starting the binary with `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:1` and asserting it prints its banner and exits 0 (SC-004 precursor; `/healthz` assertion moves in with 005)
- [ ] T047 Run `make lint` (`-D warnings`, pedantic/nursery) and `make doc` for both crates; fix `missing_docs`; confirm `cargo tree -p mbr-telemetry` with default features shows no `opentelemetry*`, `reqwest`, `tonic`, `tokio` (FR-015)
- [ ] T048 Run the feature matrix locally: `cargo check -p mbr-telemetry` for `--no-default-features`, `--features otlp-http`, `--features otlp-grpc`, `--features otlp-http,otlp-grpc,axum,json,metrics-text,config-clap`; add the matrix as a `make check-features` target if 001 did not define one (note the gap in PR description otherwise)
- [ ] T049 Write `crates/mbr-telemetry/llms.md` and `crates/mbr-metrics-text/llms.md` per `specs/001-workspace-foundation/contracts/llms-fragment.md` (six sections in order: Purpose, When not to use, Features — every cargo feature named, Environment — table from env-vars.md, Wiring example — the quickstart code fence, Test adapter — `mbr_telemetry::testing::in_memory()` / `Registry::new()` with `render()`); run `make llms` and `make llms-check`; commit the regenerated `llms.txt` and `llms-full.txt`

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: starts immediately; T002/T003/T004 parallel after T001
- **Foundational (Phase 2)**: depends on Phase 1; T005/T006 parallel, then T007 → T008 → T009. BLOCKS US1, US2, US3, US5. US4 core (`mbr-metrics-text`) depends only on Phase 1 (T002) and may start in parallel with Phase 2
- **US1 (Phase 3)**: after Phase 2. T010–T013 parallel; T014 → T018; T015/T016/T017 parallel before T018; T019 after T008
- **US2 (Phase 4)**: after US1 (T018 provides `init`, T016 provides `Providers`). T020–T022 parallel; T023 before T020 can pass; T024 after T023; T025/T026 parallel
- **US3 (Phase 5)**: after US2 T023 (`in_memory()` is the test fixture). T027/T028 parallel → T029 → T030
- **US4 (Phase 6)**: T031–T033 after T002; T034 after T023; T035/T036 parallel → T037 → T038; T039 after T037 and T023; T040 after T037
- **US5 (Phase 7)**: after Phase 2 (independent of OTel features). T041/T042 parallel → T043
- **Polish (Phase 8)**: after all desired stories; T049 last

### Within Each User Story

- Tests written first and failing before the implementation task that names them
- `error.rs`/`config.rs` before `subscriber.rs`/`exporters.rs` before `init`
- `testing.rs` before any test that asserts exported spans

### Parallel Opportunities

- Phase 1: T002 ∥ T003 ∥ T004
- Phase 2: T005 ∥ T006
- Phase 3: T010 ∥ T011 ∥ T012 ∥ T013; T015 ∥ T016 ∥ T017
- Phase 4: T020 ∥ T021 ∥ T022; T025 ∥ T026
- Phase 6 runs in parallel with Phases 3–5 on a second branch/worktree (different crate)
- Phase 7 runs in parallel with Phases 3–6

---

## Parallel Example: User Story 1

```bash
# Tests first (all fail):
Task: "T010 crates/mbr-telemetry/tests/init_never_fails.rs"
Task: "T011 crates/mbr-telemetry/tests/init_degrades.rs"
Task: "T012 unit tests in crates/mbr-telemetry/src/subscriber.rs"
Task: "T013 unit tests in crates/mbr-telemetry/src/resource.rs"
# Then independent modules:
Task: "T015 crates/mbr-telemetry/src/resource.rs"
Task: "T016 crates/mbr-telemetry/src/exporters.rs"
Task: "T017 crates/mbr-telemetry/src/propagation.rs"
```

---

## Implementation Strategy

### MVP First (US1 + US2 + US3)

1. Phases 1–2 (skeletons, config)
2. Phase 3 (US1): `init` works fmt-only and with OTLP
3. Phase 4 (US2): flush semantics proven with the in-memory exporter
4. Phase 5 (US3): trace layer — required by 005
5. **STOP and VALIDATE**: `cargo test -p mbr-telemetry --all-features`; example-service starts with and without a collector
6. Tag-ready for 005 to consume

### Incremental Delivery

- US4 (`mbr-metrics-text`) is an independent crate: ship in the same PR or the next; 005's `Hardening` metrics layer depends on it, so land before 005 Phase 4
- US5 is a one-file addition; land when convenient before the first tag

### Verification slice per task (global rule: smallest check set)

- Config/env tasks: `cargo test -p mbr-telemetry --lib`
- OTLP tasks: `cargo test -p mbr-telemetry --features otlp-http --test <name>`
- Metrics tasks: `cargo test -p mbr-metrics-text --all-features`
- Batch-end: `make check` once

---

## Notes

- `[P]` tasks touch different files; never two tasks editing `lib.rs` at once
- Each integration test that needs the real global subscriber lives in its own `tests/*.rs` binary (research R14)
- No `tokio::time::sleep` anywhere in tests; use `FakeClock` for the throttle and `SimpleSpanProcessor` for synchronous export
- Commit after each phase at minimum (signed, via `gitops`), one task per commit preferred
