# Feature Specification: API Errors, Health Probes and HTTP Test Kit

**Feature Branch**: `003-errors-health-testkit`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "Three small crates: mbr-errors (ApiError with log-and-hide internal, {\"error\"} or problem+json bodies, request-id echo, From impls behind features, async-graphql ErrorExtensions), mbr-health (HealthCheck trait, hard/soft, timeouts, /healthz /readyz + aliases, text or JSON, Readiness atomics), mbr-testkit (Clock, RandomSource fakes) + mbr-testkit-http (oneshot helpers, spawn -> ServerHandle)"

**Research**: `docs/research/03-server-observability-patterns.md` §5 (Health), §6 (Errors), §9 (Testing), §1 (nats-map `spawn()->ServerHandle`), §2 (finops request id)

## Context

Three pieces of plumbing are re-typed in every axum service and drift immediately. **Errors**: slam has `ApiError{status,message}` with `internal(cause)` that logs the cause and hides it, serialised as `{"error": msg}`; fathom duplicates an `error(StatusCode,&str)` helper per crate; offroad has `ApiError(StatusCode,String)` with `From` impls; finops has RFC 7807 `problem.rs` `{type,title,status,code}` used by every layer and rewrites unclassified GraphQL errors to `INTERNAL` with a `requestId` extension; bopomofo extends GraphQL errors with `code`; nats-map, bopomofo and mimir return bare `(StatusCode, &str)`. **Health**: slam, nats-map and fathom keel expose `/healthz` and `/readyz` with three different bodies (`ok`, `{"ok":true}`, `{"error":"database_unavailable"}`); viki uses `/health/live` and `/health/ready` with hard DB and degraded Redis checks under a 5s timeout and a `{status,checks,timestamp}` JSON body; k8s-reaper computes readiness from atomics (caches synced, config applied, last cycle within 3·interval) and returns a one-line 503 reason; finops, bopomofo, offroad and gh-audit expose `/healthz` with no checks at all. **Testing**: `tower::ServiceExt::oneshot` is used in 74 slam files and 25 finops files with locally written `send_json`/`get_json` wrappers (`slam libs/testkit::http`); nats-map's `spawn()->ServerHandle{addr, shutdown}` and fathom's `serve_until` are the two real-port harnesses; slam, fathom and k8s-reaper inject env lookups and clocks separately. This feature delivers `mbr-errors`, `mbr-health`, `mbr-testkit` (runtime-agnostic fakes) and `mbr-testkit-http` so `mbr-server` (005) and every adapter crate share one error body, one probe contract and one test harness.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Handler returns a consistent API error without leaking internals (Priority: P1)

A handler author writes `Err(ApiError::internal(err))` for anything unexpected and `Err(ApiError::bad_request("code", "message"))` for client faults. The client receives the body shape the service chose at startup, with a stable machine-readable `code` and the request id; the cause of an internal error appears only in the server log.

**Why this priority**: Every HTTP crate in this workspace (auth-axum, graphql-axum, server) returns errors; agreeing on the shape first removes a class of per-adapter divergence.

**Independent Test**: `ApiError::internal(io::Error)` converted via `IntoResponse` yields 500, a body with no `io::Error` text, and one `tracing::error!` event captured by a test subscriber containing the cause.

**Acceptance Scenarios**:

1. **Given** `ErrorFormat::Simple`, **When** `ApiError::not_found("user_not_found", "no such user")` is rendered, **Then** the response is 404, `content-type: application/json`, body `{"error":"no such user","code":"user_not_found","requestId":"<id>"}` when a request id extension is present, and without `requestId` otherwise.
2. **Given** `ErrorFormat::Problem`, **When** the same error is rendered, **Then** the response is 404, `content-type: application/problem+json`, body `{"type":"about:blank","title":"Not Found","status":404,"code":"user_not_found","detail":"no such user","requestId":"<id>"}`.
3. **Given** `ApiError::internal(sqlx::Error::PoolTimedOut)`, **When** rendered, **Then** the status is 500, `code` is `internal`, `message`/`detail` is the fixed string `internal server error`, and the cause is logged at `error` with `error.kind` and the request id.
4. **Given** a handler returning `Result<Json<T>, ApiError>`, **When** `?` is applied to a `sqlx::Error::RowNotFound` with feature `sqlx`, **Then** it maps to 404 `not_found`; any other `sqlx::Error` maps to `internal`.

---

### User Story 2 - GraphQL resolvers surface the same codes (Priority: P2)

A resolver returns `ApiError`; async-graphql clients see `extensions.code` and `extensions.requestId`, and unclassified errors are rewritten to `INTERNAL` so stack-like messages never reach the browser.

**Why this priority**: bopomofo and finops both do this by hand and feature 009 (graphql-axum) needs the hook to exist before it is written. Not blocking for plain REST services.

**Independent Test**: Execute a schema whose resolver returns `ApiError::forbidden(..)` through `async_graphql::Schema::execute`; assert `errors[0].extensions.code == "forbidden"`.

**Acceptance Scenarios**:

1. **Given** feature `graphql`, **When** `ApiError` is converted with `ErrorExtensions`, **Then** the GraphQL error carries `code` (the `ApiError` code), `status` (numeric) and `requestId` when known.
2. **Given** a resolver that panics into a plain `async_graphql::Error` string, **When** the response passes through `mbr_errors::graphql::classify`, **Then** the message is replaced by `internal server error` and `code` is `internal`.

---

### User Story 3 - Service exposes liveness and readiness that Kubernetes can trust (Priority: P1)

An operator deploys a service with the fluxified probe defaults. `/healthz` returns 200 instantly and never touches a dependency; `/readyz` runs the registered checks under a timeout and returns 503 with a one-line reason while the database is down or the initial sync has not completed, flipping to 200 when it has.

**Why this priority**: Constitution Principle V makes `HealthCheck` the contract every adapter implements and fluxified probes depend on the paths. Second P1 because adapters in features 006–008 implement the trait.

**Independent Test**: `health_router` with one hard check returning `Status::Down("db unreachable")` and one soft check returning `Status::Degraded(..)`: `/readyz` is 503 with body `db unreachable`; swap the hard check to `Up` and the response is 200 (text `ok`, or JSON with `status: "degraded"`).

**Acceptance Scenarios**:

1. **Given** a router from `health_router(checks)`, **When** `GET /healthz` is called while every check would block forever, **Then** it returns 200 `ok` within 10 ms.
2. **Given** a hard check that takes 6 s, **When** `GET /readyz` is called with the default 5 s per-check timeout, **Then** it returns 503 with reason `db: timeout after 5s`.
3. **Given** `HealthFormat::Json`, **When** `GET /readyz` is called with one `Up` and one `Degraded("redis slow")` check, **Then** the response is 200 with body `{"status":"degraded","checks":{"db":{"status":"up","durationMs":3},"redis":{"status":"degraded","reason":"redis slow","durationMs":12}},"timestamp":"<rfc3339>"}`.
4. **Given** a `Readiness` handle registered as a check, **When** the service has not yet called `readiness.set_synced(true)`, **Then** `/readyz` is 503 with reason `not synced`; after the call it passes.
5. **Given** the router, **When** `GET /health/live` and `GET /health/ready` are called, **Then** they behave identically to `/healthz` and `/readyz`.

---

### User Story 4 - Test author exercises a router in-process and on a real port (Priority: P1)

A test author sends JSON to an axum `Router` with one call and gets a typed response, or starts the router on `127.0.0.1:0`, gets its address, drives it with `reqwest`/wiremock-style clients, and shuts it down deterministically at the end of the test.

**Why this priority**: Every crate's tests in this workspace are written against this kit; it must exist before conformance suites in later features.

**Independent Test**: `send_json(&app, "POST", "/echo", &json!({"a":1}))` returns `(StatusCode, Value)`; `spawn(app)` returns an address that accepts a TCP connection and `shutdown()` closes it within 1 s.

**Acceptance Scenarios**:

1. **Given** an axum `Router`, **When** `get_json::<T>(&app, "/path")` is called, **Then** it uses `tower::ServiceExt::oneshot`, asserts no body-read error, and returns `(StatusCode, T)` deserialised with a readable panic message on mismatch.
2. **Given** `spawn(router).await`, **When** inspected, **Then** `ServerHandle { addr: SocketAddr, .. }` is bound to a loopback port and `handle.shutdown().await` resolves after the accept loop has stopped.
3. **Given** a test using `FakeClock::new(epoch)`, **When** `clock.advance(Duration::from_secs(60))` is called, **Then** `clock.now()` reflects it and no wall-clock sleep occurs.
4. **Given** `FakeRandom::from_seed(7)`, **When** `fill_bytes` is called twice across two test runs, **Then** both runs produce identical bytes.

---

### User Story 5 - Adapter author plugs a dependency into readiness (Priority: P2)

An adapter author (Postgres pool, NATS client, OIDC discovery) implements `HealthCheck` once; the service author registers it with a name and hard/soft classification without writing probe code.

**Why this priority**: This is how Principle V propagates; it requires US3 and is exercised by features 006–008.

**Independent Test**: A fake `HealthCheck` is registered via `HealthChecks::new().hard("db", check)`; the conformance helper `mbr_health::testkit::assert_check_contract(check)` passes.

**Acceptance Scenarios**:

1. **Given** a type implementing `HealthCheck`, **When** registered with `.soft("cache", c)`, **Then** its `Down` result yields overall `degraded` with 200, not 503.
2. **Given** a `HealthCheck` that panics, **When** `/readyz` runs, **Then** the panic is caught per check, reported as `Down("panicked")` and the other checks still run.

---

### Edge Cases

- No request id extension present: both error bodies omit `requestId` rather than emitting null.
- `ApiError` created with a 2xx or 3xx status: construction is a debug assertion failure and clamps to 500 in release.
- A check name is registered twice: `HealthChecks` panics at build time (configuration error, not runtime).
- `/readyz` is hit concurrently: checks run on each request; no caching, by design, matching slam. A `cache_for(Duration)` is explicitly out of scope.
- JSON health body on a hard failure: still 503, `status: "down"`, the failing check's reason retained; the text format uses the first failing hard check as the one-line reason.
- `spawn` when the runtime is current-thread: works, since the server runs as a task; `ServerHandle` dropped without `shutdown()` aborts the task.
- `send_json` against a router that returns a streaming body: the helper collects up to 16 MiB and panics with the size otherwise.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Crate `mbr-errors` MUST define `ApiError { status: StatusCode, code: Cow<'static, str>, message: Cow<'static, str>, request_id: Option<String>, cause: Option<Box<dyn Error + Send + Sync>> }` with constructors `new(status, code, message)`, `bad_request`, `unauthorized`, `forbidden`, `not_found`, `conflict`, `unprocessable`, `too_many_requests`, `internal(cause)` and `with_request_id(id)`.
- **FR-002**: `ApiError::internal(cause)` MUST set status 500, code `internal`, message `internal server error`, and on `IntoResponse` MUST emit `tracing::error!(error = %cause, error.kind, request_id)` exactly once; the cause MUST never appear in the body.
- **FR-003**: Body format MUST be selectable by `ErrorFormat { Simple, Problem }` set either per-error (`.format(..)`) or process-wide via `mbr_errors::set_default_format(ErrorFormat)` (a `OnceLock`, default `Simple`); `Problem` MUST emit `application/problem+json` with `type` (default `about:blank`, overridable per code via `ProblemTypes` registry), `title` (canonical reason phrase), `status`, `code`, `detail`, `requestId`.
- **FR-004**: `IntoResponse` for `ApiError` MUST read the request id from a `RequestId(String)` response extension inserted by the server layer (finops `layers/request_id.rs`, delivered in feature 005) when `request_id` is `None`.
- **FR-005**: Feature-gated `From` impls MUST exist: `sqlx` (`RowNotFound → not_found`, others `internal`), `reqwest` (timeout → 504 `upstream_timeout`, connect → 502 `upstream_unavailable`, others `internal`), `serde_json` (→ 400 `invalid_json`), `axum` rejections (`JsonRejection`, `PathRejection`, `QueryRejection` → 400/422 with their reason as `message`). Default features: none.
- **FR-006**: Feature `graphql` MUST implement `async_graphql::ErrorExtensions` for `ApiError` setting `code`, `status`, `requestId`, and provide `graphql::classify(response) -> Response` that rewrites errors lacking a `code` extension to `code: internal` with the fixed message, logging the original.
- **FR-007**: Crate `mbr-health` MUST define `trait HealthCheck: Send + Sync { fn name(&self) -> &str; fn check(&self) -> impl Future<Output = Status> + Send; }` with `enum Status { Up, Degraded(Cow<'static,str>), Down(Cow<'static,str>) }`, a `DynHealthCheck` object-safe wrapper for `Arc<dyn ..>`, and an in-memory `StaticCheck(Status)` plus `ReadinessCheck` implementations with no I/O.
- **FR-008**: `HealthChecks` builder MUST offer `.hard(name, check)`, `.soft(name, check)`, `.timeout(Duration)` (default 5 s, per check, concurrent via `join_all`), `.format(HealthFormat::{Text, Json})` (default `Text`), and `.finish()`; `health_router(checks) -> axum::Router<S>` MUST route `/healthz`, `/health/live` (always 200 `ok`, no checks executed) and `/readyz`, `/health/ready` (checks executed).
- **FR-009**: Readiness aggregation MUST be: any hard `Down` or timeout → 503; otherwise any `Degraded` or soft `Down` → 200 with status `degraded`; otherwise 200 `up`. Text body MUST be `ok` on success and the first failing hard check's `name: reason` on 503. JSON body MUST be `{status, checks: {name: {status, reason?, durationMs}}, timestamp}` with `Cache-Control: no-store`.
- **FR-010**: `Readiness` MUST be a `Clone` handle over `Arc<AtomicBool>` flags created by `Readiness::flags(&["synced", "config_applied"])` with `set(name, bool)`, `is_ready()`, and `last_cycle(Instant)` plus `.max_cycle_age(Duration)` so "last cycle within 3·interval" (k8s-reaper) is expressible; it implements `HealthCheck` reporting the first unmet flag as the reason.
- **FR-011**: `mbr-health` core MUST not depend on axum; the router lives behind feature `axum`. Every check execution MUST be wrapped in a `tracing` span `health.check{name}` recording `status` and `duration_ms`.
- **FR-012**: Crate `mbr-testkit` MUST define `trait Clock { fn now(&self) -> SystemTime; fn instant(&self) -> Instant; }` with `SystemClock` and `FakeClock { new(SystemTime), advance(Duration), set(SystemTime) }`, and `trait RandomSource { fn fill_bytes(&self, &mut [u8]); }` with `OsRandom` and `FakeRandom::from_seed(u64)` (ChaCha-based, deterministic). Both traits are `Send + Sync` and dyn-compatible; `FakeClock` is `Clone` and shares state.
- **FR-013**: Crate `mbr-testkit-http` MUST expose `async fn oneshot(app: &Router, req: Request<Body>) -> Response<Bytes>`, `send_json<B: Serialize, T: DeserializeOwned>(app, method, path, &B) -> (StatusCode, T)`, `get_json<T>(app, path)`, `get_bytes(app, path) -> (StatusCode, HeaderMap, Bytes)`, each accepting an optional `headers` via a `RequestBuilderExt`, lifted from slam `libs/testkit::http`.
- **FR-014**: `mbr-testkit-http` MUST expose `async fn spawn(app: Router) -> ServerHandle` binding `127.0.0.1:0` with `addr: SocketAddr`, `url(path) -> String`, `shutdown(self) -> impl Future` (oneshot + graceful), and `Drop` aborting the task; `spawn_with(app, listener)` MUST accept a caller-provided `TcpListener`.
- **FR-015**: `mbr-testkit-http` MUST provide `capture_logs() -> LogCapture` (a `tracing` subscriber layer recording events for assertions) so FR-002's log-and-hide behaviour is testable without stderr parsing.
- **FR-016**: All four crates MUST be `#![forbid(unsafe_code)]`, ship `llms.md` and a compiling doctest wiring example, and be listed in `llms.txt`. `mbr-testkit*` are `publish = true` dev-dependency crates with a `README` note that they are for tests only.

### Key Entities

- **ApiError**: the single HTTP error value: status, stable code, user-safe message, optional request id, hidden cause.
- **ErrorFormat**: `Simple` (`{"error"}`) or `Problem` (RFC 7807); chosen per service.
- **HealthCheck / Status**: the probe contract every adapter implements; `Up`, `Degraded`, `Down`.
- **HealthChecks**: the registry of named hard/soft checks with timeout and output format.
- **Readiness**: atomics-backed flag set usable from background tasks.
- **ServerHandle**: address plus shutdown for a router running on a real loopback port.
- **Clock / RandomSource**: injectable time and randomness with deterministic fakes.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: slam, fathom keel, offroad and finops can replace their local error type with `mbr_errors::ApiError` with no change to the JSON bodies their existing clients parse (finops via `Problem`, the others via `Simple`).
- **SC-002**: `/healthz` p99 latency under `oneshot` load is under 1 ms with any number of registered checks; `/readyz` never exceeds `timeout + 50 ms`.
- **SC-003**: Every adapter crate in features 006–008 implements `HealthCheck` and passes `assert_check_contract` without crate-local probe code.
- **SC-004**: Every HTTP test in this workspace uses `mbr-testkit-http`; `grep -r "oneshot(" crates/*/tests` outside the testkit returns zero direct `tower::ServiceExt` uses.
- **SC-005**: No test in the workspace calls `tokio::time::sleep` or `SystemTime::now()` directly; all use `FakeClock`.

## Assumptions

- `mbr-testkit` (core fakes) is a separate crate from `mbr-testkit-http` so non-HTTP crates (storage, events) can depend on it without axum; this is the documented reason for two crates.
- Request-id generation (32-hex, discard client header) belongs to the server layers in feature 005; `mbr-errors` only reads the extension.
- `Problem.type` defaults to `about:blank`; finops-style per-code type URIs are an opt-in registry, not a requirement for adopters.
- Health check results are not cached; viki's pool-stats and schema-hash endpoints are out of scope (`/health/schema` returns to the graphql crate).
- `axum` 0.8 route syntax; `tower` 0.5 `ServiceExt::oneshot`. Both are already the versions in slam and finops.
- Panic catching per check uses `tokio::task::spawn` join errors, not `catch_unwind`, keeping the crate `forbid(unsafe_code)`-clean.
