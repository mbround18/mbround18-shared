# Research: API Errors, Health Probes and HTTP Test Kit

Source patterns: `docs/research/03-server-observability-patterns.md` §5 (Health), §6 (Errors), §9 (Testing), §1 (nats-map `spawn()->ServerHandle`, fathom `serve_until`), §2 (finops `layers/request_id.rs`). Each item is a decision with rationale and rejected alternatives; items marked **Assumption** resolve a gap or conflict in `spec.md`.

## R1. `ApiError` shape and construction
- **Decision**: `pub struct ApiError { status, code: Cow<'static, str>, message: Cow<'static, str>, request_id: Option<String>, cause: Option<Box<dyn Error + Send + Sync>>, cause_kind: Option<&'static str>, format: Option<ErrorFormat> }` with private fields and accessor methods (`status()`, `code()`, `message()`, `request_id()`). Constructors per FR-001; `internal<E: Error + Send + Sync + 'static>(cause: E)` records `std::any::type_name::<E>()` as `cause_kind`. A 2xx/3xx status is a `debug_assert!` and clamps to 500 in release.
- **Rationale**: slam's `ApiError{status,message}` + finops' `code` field, unified. Private fields let `cause_kind` and `format` exist without appearing in the FR-001 list; `#[non_exhaustive]` is not needed on a struct with private fields.
- **Alternatives**: an enum of well-known errors (adopters need arbitrary codes); public fields (would freeze the layout).

## R2. Request id transport: request extension + task-local
- **Decision**: `mbr_errors::RequestId(pub String)` is `Clone` and is the type the 005 layer inserts into **request** extensions and echoes in the `x-request-id` response header. `mbr_errors::request_id::scope(id, fut)` runs `fut` inside a `tokio::task_local!` so `IntoResponse for ApiError` can read it when `request_id` is `None`; the layer wraps the inner service call in `scope`. The rendered response also gets the `RequestId` inserted into its **response** extensions so the layer never parses the body.
- **Rationale**: FR-004 says "response extension inserted by the server layer"; `IntoResponse` runs before the layer sees the response and has no request in hand, so a response extension cannot be the *input*. The task-local is the only mechanism that lets `?`-converted errors in deep code carry the id without threading it through signatures. finops does the equivalent by rewriting GraphQL extensions in the layer.
- **Assumption**: spec wording "response extension" is read as "the server layer makes the id available; the error puts it in the body and in its response extensions". Documented in the contract.
- **Alternatives**: `thread_local!` (wrong under tokio work-stealing); require handlers to extract `Extension<RequestId>` and call `.with_request_id()` (still supported, but not required).

## R3. `error.kind` field
- **Decision**: `error.kind` = `cause_kind` (type name of the cause, e.g. `sqlx::Error`) when present, else the `code`. Logged once in `render()` via a `std::sync::Once`-free approach: rendering consumes `self` (`IntoResponse` takes `self`), so "exactly once" is structural.
- **Rationale**: FR-002 names the field but not the value; a type name is what an on-call engineer greps for. The 004 telemetry conventions reuse the same key.
- **Assumption**: spec does not define `error.kind`; type name chosen.

## R4. Rendering dependencies and features
- **Decision**: `serde_json` and `http` are required dependencies of `mbr-errors` (the body is JSON; no feature can turn it off). Therefore `From<serde_json::Error>` is always available and there is **no** `serde_json` feature. Features: `axum` (IntoResponse + rejection `From`s), `sqlx`, `reqwest`, `graphql`. Default features empty, so the crate without features is usable from a CLI or MCP server to format errors.
- **Rationale**: FR-005 lists `serde_json` among feature-gated impls, but gating a `From` on a crate we must link anyway is confusing. Keeping `axum` optional honours constitution I.
- **Assumption**: `serde_json` feature dropped; impl is unconditional.

## R5. `ErrorFormat` selection and `ProblemTypes`
- **Decision**: `set_default_format(ErrorFormat)` stores in a `OnceLock<ErrorFormat>`; second call returns `Err(ErrorFormat)` (the one that stayed) rather than panicking. Per-error `.format(f)` overrides. `ProblemTypes` is a `BTreeMap<&'static str, Cow<'static, str>>` installed once via `set_problem_types(ProblemTypes)` (also `OnceLock`); lookup by `code`, default `about:blank`.
- **Rationale**: finops needs per-code URIs; everyone else is happy with `about:blank`. `OnceLock` matches "process-wide, set at startup".
- **Alternatives**: `ArcSwap` (runtime change of error format is not a use case); passing format via axum state (errors are constructed far from state).

## R6. `HealthCheck` trait shape and object safety
- **Decision**: `pub trait HealthCheck: Send + Sync { fn name(&self) -> &str; fn check(&self) -> impl Future<Output = Status> + Send; }` (RPITIT). `pub trait DynHealthCheck: Send + Sync { fn name(&self) -> &str; fn check_dyn(&self) -> Pin<Box<dyn Future<Output = Status> + Send + '_>>; }` with a blanket impl for every `T: HealthCheck`. The registry stores `Arc<dyn DynHealthCheck>`; `.hard(name, check)` accepts `impl HealthCheck + 'static` and overrides the check's own `name()` with the registered name (the registered name is authoritative, so the same type can be registered twice under different names).
- **Rationale**: constitution III (RPITIT, `dyn` wrapper only at the `Arc<dyn>` boundary).
- **Assumption**: FR-007 gives `HealthCheck::name()` and FR-008 gives `.hard(name, check)`; the registered name wins and `name()` is used by `assert_check_contract` and as the default in `HealthChecks::hard_named(check)` (no explicit name).

## R7. Timestamp injection
- **Decision**: `HealthChecks::now_fn(fn() -> SystemTime)` (default `SystemTime::now`); JSON `timestamp` is `humantime::format_rfc3339_millis(now())`. `Readiness::last_cycle(Instant)` compares against `Instant::now()` inside `check()`; tests construct `Instant::now() - age` (pure arithmetic, no sleep).
- **Rationale**: see Complexity Tracking in plan.md. `humantime` is tiny and dependency-free compared with `chrono`/`time`/`jiff`.
- **Alternatives**: `mbr_testkit::Clock` dependency (test-only crate); `chrono` (large, not needed).

## R8. Per-check timeout and panic isolation
- **Decision**: every check runs as `tokio::spawn(async move { check.check_dyn().await })` wrapped in `tokio::time::timeout(d, ..)`, all joined with `futures::future::join_all`. `JoinError::is_panic()` → `Status::Down("panicked")`; timeout → `Status::Down(format!("timeout after {d:?}"))` rendered as `timeout after 5s` (via `humantime::format_duration`). Duration measured with `Instant` around each spawn.
- **Rationale**: spec Assumption (no `catch_unwind`); concurrent execution keeps `/readyz` at `max(check) ≤ timeout`, not the sum.
- **Alternatives**: `FuturesUnordered` (same effect, more code); sequential (violates SC-002).

## R9. Aggregation and rendering live in core
- **Decision**: `HealthChecks::run().await -> Report { overall: Overall, checks: Vec<CheckResult>, timestamp }`; `Report::status_code() -> u16` (200/503), `Report::text() -> String`, `Report::json() -> serde_json::Value`. The axum router (feature `axum`) only maps `Report` to a response and adds `Cache-Control: no-store`. `/healthz` and `/health/live` return a constant `200 ok` without touching the registry.
- **Rationale**: constitution I — a CLI `my-service readyz` subcommand or an MCP server can reuse `run()`/`text()` with no HTTP.

## R10. Test-kit request helpers and headers
- **Decision**: `oneshot(app, req)`, `send::<T>(app, req) -> (StatusCode, T)`, `send_raw(app, req) -> (StatusCode, HeaderMap, Bytes)`, plus sugar `send_json(app, method, path, &body)`, `get_json(app, path)`, `get_bytes(app, path)`. Headers are added by building the request: `request(Method::POST, "/x").header("authorization", "Bearer t").json(&body)` where `RequestBuilderExt` (on `http::request::Builder`) offers `.json(&impl Serialize) -> Request<Body>` and `.empty() -> Request<Body>`. `method` parameters accept `impl TryInto<Method>` so `"POST"` works (US4 independent test). Bodies are collected with `http_body_util::Limited` at 16 MiB and panic with the size when exceeded.
- **Rationale**: slam's helpers lifted; FR-013's "optional headers via a `RequestBuilderExt`" is satisfied without `Option<HeaderMap>` parameters that make every call noisy.
- **Assumption**: no `headers` parameter on the sugar functions; the builder path is the header path.

## R11. `LogCapture`
- **Decision**: `capture_logs() -> LogCapture` builds a `tracing_subscriber::Registry` with a recording layer and installs it with `tracing::subscriber::set_default`, keeping the `DefaultGuard` inside `LogCapture`. Events are recorded as `CapturedEvent { level, target, message, fields: BTreeMap<String, String> }` (field values via `Debug`/`Display` visitor). Methods: `events()`, `count(Level) -> usize`, `find(Level, &str) -> Option<CapturedEvent>`, `assert_once(Level, &str)`. Documented limitation: scoped to the current thread, so use `#[tokio::test]` (current-thread) or `block_on`; multi-thread runtimes need `with_default` around spawned tasks.
- **Rationale**: a global subscriber cannot be installed per test; `set_default` is the idiomatic per-test seam.
- **Alternatives**: `tracing-test` crate (global, feature-gated noise); parsing stderr (spec forbids).

## R12. `spawn()` harness
- **Decision**: `spawn(app)` = `spawn_with(app, TcpListener::bind("127.0.0.1:0").await)`; `axum::serve(listener, app).with_graceful_shutdown(rx)` on a `tokio::spawn`ed task; `ServerHandle { addr, shutdown_tx: Option<oneshot::Sender<()>>, task: Option<JoinHandle<io::Result<()>>> }`; `shutdown(self)` sends and awaits the task; `Drop` aborts if the task is still present. `url(path)` = `format!("http://{addr}{path}")`.
- **Rationale**: nats-map pattern; works on current-thread runtimes because the server is a task, not a thread.

## R13. `FakeRandom` and `FakeClock` internals
- **Decision**: `FakeRandom(Mutex<ChaCha12Rng>)` from `rand_chacha` 0.9 seeded with `SeedableRng::seed_from_u64`; `OsRandom` uses `getrandom::fill` and panics with a clear message on OS failure (randomness failure is unrecoverable; documented). `FakeClock(Arc<Mutex<State { now: SystemTime, instant_base: Instant, offset: Duration }>>)`: `now()` returns `state.now`, `instant()` returns `instant_base + offset`; `advance(d)` adds to both; `set(t)` sets `now` only (instants are monotonic). `Clone` shares the `Arc`.
- **Rationale**: FR-012 (ChaCha-based, `Clone` shares state). ChaCha12 is the `rand` default and fast enough.

## R14. Status for soft `Down` and text reason ordering
- **Decision**: `Overall` is computed as: any hard `Down`/timeout/panic → `Down` (503); else any `Degraded` (either kind) or soft `Down` → `Degraded` (200); else `Up`. Text body on 503 is `"{name}: {reason}"` of the **first registered** failing hard check (registration order is preserved with a `Vec`, not a map). JSON keeps per-check `status` as the check reported it (`down` for a soft check that is down) while `status` at the top is `degraded`.
- **Rationale**: FR-009 + edge case "JSON health body on a hard failure".

## R15. `/readyz` concurrency and caching
- **Decision**: no caching, no single-flight; each request runs the checks. Documented in `docs/guides/health.md` with the fluxified periods (10 s readiness) showing why this is fine.
- **Rationale**: spec edge case; `cache_for` out of scope.

## R16. Example-service wiring
- **Decision**: `apps/example-service` mounts `health_router(HealthChecks::new().hard("ready", readiness).soft("static", StaticCheck(Status::Up)).finish())` and a `GET /api/boom` route returning `ApiError::internal(io::Error)` so the log-and-hide behaviour is observable end to end. It still only binds when 005 lands; in this feature the router is built and unit-tested via `mbr-testkit-http`.
- **Rationale**: constitution "an example in `apps/` exercises it".
