# Tasks: API Errors, Health Probes and HTTP Test Kit

**Input**: Design documents from `/specs/003-errors-health-testkit/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/ (api-error-json.md, health-endpoints.md, health-check-trait.md, testkit-api.md), quickstart.md. Features 001 (workspace, `xtask llms`) and 002 (`mbr-config`, used only by the example service) merged.

**Tests**: Required. Constitution IV (TDD, conformance suite for every trait) and SC-004/SC-005 (all HTTP tests through `mbr-testkit-http`; no `SystemTime::now()`/`sleep` in tests). Each test task precedes its implementation task and must fail first.

**Organization**: `mbr-testkit` and `mbr-testkit-http` (US4, P1) come first because US1's log-and-hide test and US3's router tests depend on `LogCapture` and `oneshot`. Then US1 errors (P1), US3 health (P1), US5 adapter plug-in (P2), US2 GraphQL (P2), polish.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: US1 ApiError · US2 GraphQL · US3 probes · US4 test kit · US5 adapter check

## Path Conventions

Four library crates: `crates/mbr-errors/`, `crates/mbr-health/`, `crates/mbr-testkit/`, `crates/mbr-testkit-http/` (each `src/`, `tests/`, `README.md`, `llms.md`). Guides in `docs/guides/`. Wiring reference in `apps/example-service/`.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Four crate skeletons compiling with zero features under `make lint`.

- [x] T001 Add workspace dependencies to `Cargo.toml` `[workspace.dependencies]`: `axum = { version = "0.8", default-features = false, features = ["http1", "json", "tokio", "query"] }`, `tower = { version = "0.5", features = ["util"] }`, `http = "1"`, `http-body-util = "0.1"`, `bytes = "1"`, `serde_json = "1"`, `futures = "0.3"`, `humantime = "2"`, `rand_core = "0.9"`, `rand_chacha = "0.9"`, `getrandom = "0.3"`, `async-graphql = { version = "7", default-features = false }`, `sqlx = { version = "0.8", default-features = false }`, `reqwest = { version = "0.12", default-features = false, features = ["rustls-tls"] }`; ensure `tokio = { version = "1", default-features = false }` and `tracing-subscriber = { version = "0.3", features = ["registry", "fmt"] }`
- [x] T002 [P] Create `crates/mbr-testkit/Cargo.toml` (workspace-inherited fields, `lints.workspace = true`, deps `rand_core`, `rand_chacha`, `getrandom`; `description = "Deterministic Clock and RandomSource fakes for tests"`) and `crates/mbr-testkit/src/lib.rs` (`#![forbid(unsafe_code)]`, `mod clock; mod random;` stubs, crate docs stating "dev-dependency crate")
- [x] T003 [P] Create `crates/mbr-testkit-http/Cargo.toml` (deps `mbr-testkit` path, `axum`, `tower`, `http`, `http-body-util`, `bytes`, `serde`, `serde_json`, `tokio` features `net rt sync macros`, `tracing`, `tracing-subscriber`) and `crates/mbr-testkit-http/src/lib.rs` (`pub use mbr_testkit::*;`, module stubs `oneshot`, `spawn`, `logs`)
- [x] T004 [P] Create `crates/mbr-errors/Cargo.toml` (`[features] default = []`, `axum = ["dep:axum"]`, `sqlx = ["dep:sqlx"]`, `reqwest = ["dep:reqwest"]`, `graphql = ["dep:async-graphql"]`; deps `http`, `serde`, `serde_json`, `thiserror`, `tracing`, `tokio` features `rt`; dev-deps `mbr-testkit-http`, `tokio` `macros rt`, `axum` full for tests, `sqlx` `runtime-tokio`, `reqwest`, `async-graphql`) and `crates/mbr-errors/src/lib.rs` with module stubs and feature gates
- [x] T005 [P] Create `crates/mbr-health/Cargo.toml` (`[features] default = []`, `axum = ["dep:axum", "dep:http"]`; deps `tokio` features `rt time macros`, `futures`, `tracing`, `serde`, `serde_json`, `humantime`; dev-deps `mbr-testkit-http`, `tokio` `rt-multi-thread test-util`) and `crates/mbr-health/src/lib.rs` with module stubs (`check`, `registry`, `report`, `readiness`, `testkit`, `#[cfg(feature = "axum")] axum`)
- [x] T006 Create `README.md` stubs for all four crates (`crates/mbr-errors/README.md`, `crates/mbr-health/README.md`, `crates/mbr-testkit/README.md`, `crates/mbr-testkit-http/README.md`); the two testkit READMEs open with "Test-only: add under `[dev-dependencies]`"; `cargo build --workspace` and `cargo build --workspace --all-features` succeed with zero warnings

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: The test kit (US4) is the foundation every other story's tests are written with, so US4's core lands here as the blocking prerequisite. (US4 is itself a P1 story; its real-port and log-capture parts complete in Phase 3.)

### Tests (write first, must fail)

- [x] T007 [P] [US4] Write `crates/mbr-testkit/tests/clock.rs`: `FakeClock::new(epoch).now() == epoch`; `advance(60s)` moves `now()` by 60 s and `instant()` by 60 s; `set(t)` changes `now()` and leaves `instant()` unchanged; a `clone()` observes an `advance` on the original (shared state); `SystemClock` only has a `fn assert_clock<C: Clock>()` compile check; `Arc<dyn Clock>` compiles
- [x] T008 [P] [US4] Write `crates/mbr-testkit/tests/random.rs`: two `FakeRandom::from_seed(7)` instances produce identical 64-byte outputs; `from_seed(8)` differs; hard-coded expected first 8 bytes for seed 7 (stability across runs/platforms); `RandomSourceExt::u64` and `bytes::<16>` work; `Arc<dyn RandomSource>` compiles; `OsRandom` fills 32 bytes that are not all zero
- [x] T009 [P] [US4] Write `crates/mbr-testkit-http/tests/oneshot.rs` with an echo `Router` (`POST /echo` returns the JSON it got, `GET /text` returns `"hi"`, `GET /headers` returns the `authorization` header as JSON, `GET /big` returns 17 MiB): `send_json(&app, "POST", "/echo", &json!({"a":1}))` → `(200, json!({"a":1}))`; `get_json::<Value>` of `/echo` → 405; `get_bytes(&app, "/text")` → `(200, headers with content-type, b"hi")`; `request("GET", "/headers").bearer("t").empty()` through `send::<Value>` → `"Bearer t"`; `#[should_panic(expected = "failed to deserialise")]` for `get_json::<u32>(&app, "/text")`; `#[should_panic(expected = "exceeded 16 MiB")]` for `/big`

### Implementation

- [x] T010 [P] [US4] Implement `crates/mbr-testkit/src/clock.rs` (`Clock`, `SystemClock`, `FakeClock` per research R13, forwarding impls for `Arc`/`&`/`Box`) and `crates/mbr-testkit/src/random.rs` (`RandomSource`, `RandomSourceExt` blanket, `OsRandom`, `FakeRandom`); re-export from `lib.rs`
- [x] T011 [P] [US4] Implement `crates/mbr-testkit-http/src/oneshot.rs` per `contracts/testkit-api.md` (`oneshot`, `send`, `send_raw`, `send_json`, `get_json`, `get_bytes`, `request`, `RequestBuilderExt`, 16 MiB `Limited`, readable panic messages)
- [x] T012 Run `cargo test -p mbr-testkit -p mbr-testkit-http --test clock --test random --test oneshot`; `make lint` green (testkit crates allow `clippy::unwrap_used`/`expect_used`/`panic` via `#![allow]` at crate level with a comment citing contracts/testkit-api.md)

**Checkpoint**: `send_json`/`get_json`/`FakeClock`/`FakeRandom` available to every later test.

---

## Phase 3: User Story 4 - Test kit: real port and log capture (Priority: P1) 🎯 MVP

**Goal**: finish `mbr-testkit-http` with `spawn()`/`ServerHandle` and `capture_logs()`.

**Independent Test**: `cargo test -p mbr-testkit-http`.

### Tests for User Story 4 (write first, must fail)

- [x] T013 [P] [US4] Write `crates/mbr-testkit-http/tests/spawn.rs`: `spawn(app).await.addr` is loopback with a non-zero port; a raw `tokio::net::TcpStream::connect(addr)` succeeds; `url("/x")` equals `format!("http://{addr}/x")`; `handle.shutdown().await` completes under `tokio::time::timeout(1s)` (test-util paused time not used here — the timeout is a guard, not a sleep); after shutdown a new `connect` fails; `spawn_with(app, listener)` reuses the caller's listener's `local_addr()`; dropping a handle without `shutdown` and then connecting fails (task aborted) — run on both `#[tokio::test]` and `#[tokio::test(flavor = "multi_thread")]`
- [x] T014 [P] [US4] Write `crates/mbr-testkit-http/tests/logs.rs`: `let logs = capture_logs(); tracing::error!(error.kind = "io", "boom");` → `logs.count(Level::ERROR) == 1`, `logs.find(Level::ERROR, "boom").unwrap().fields["error.kind"] == "io"`; `assert_once(Level::ERROR, "boom")` passes; `assert_absent("hunter2")` passes; `#[should_panic]` when `assert_once` sees two matches; dropping `LogCapture` stops recording (a second `capture_logs()` starts empty)

### Implementation for User Story 4

- [x] T015 [P] [US4] Implement `crates/mbr-testkit-http/src/spawn.rs` per research R12 (`spawn`, `spawn_with`, `ServerHandle { addr, shutdown_tx, task }`, `url`, `shutdown`, `Drop`)
- [x] T016 [P] [US4] Implement `crates/mbr-testkit-http/src/logs.rs` per research R11 (`capture_logs`, `LogCapture`, `CapturedEvent`, recording `Layer` with a field visitor, `DefaultGuard` ownership, methods `events/count/find/assert_once/assert_absent`)
- [x] T017 [US4] Run `cargo test -p mbr-testkit-http`; verify `grep -rn "sleep(" crates/mbr-testkit-http/tests` is empty

**Checkpoint**: US4 complete; SC-004's harness exists.

---

## Phase 4: User Story 1 - Consistent API error without leaking internals (Priority: P1)

**Goal**: `ApiError`, both formats, log-and-hide, conversions.

**Independent Test**: `cargo test -p mbr-errors --all-features`.

### Tests for User Story 1 (write first, must fail)

- [x] T018 [P] [US1] Write `crates/mbr-errors/tests/render.rs` (core, no features): `ApiError::not_found("user_not_found", "no such user").render()` → status 404, `content_type == "application/json"`, body string exactly `{"error":"no such user","code":"user_not_found"}`; with `.with_request_id("r1")` body ends `,"requestId":"r1"}`; `.format(ErrorFormat::Problem)` → `application/problem+json` and body exactly `{"type":"about:blank","title":"Not Found","status":404,"code":"user_not_found","detail":"no such user","requestId":"r1"}`; `set_problem_types(ProblemTypes::new().with("user_not_found", "https://errors.example/user"))` reflected in `type` (this test must run in its own process or be the only one calling the setter — put in `tests/problem_types.rs`); `ApiError::new(StatusCode::OK, "x", "y")` in release-mode semantics → clamp test written as `#[cfg(not(debug_assertions))]` plus a `#[cfg(debug_assertions)] #[should_panic]` twin; `Display` of `internal(io::Error::other("disk"))` does not contain `disk`; `request_id::scope(RequestId("s1".into()), async { ApiError::forbidden("f","g").render() })` body contains `"requestId":"s1"`
- [x] T019 [P] [US1] Write `crates/mbr-errors/tests/internal.rs` (feature `axum`): with `let logs = capture_logs();`, `ApiError::internal(io::Error::other("disk on fire")).with_request_id("r9").into_response()` → status 500, collected body (via `mbr_testkit_http::oneshot` against a router whose handler returns the error) equals `{"error":"internal server error","code":"internal","requestId":"r9"}`; `logs.assert_once(Level::ERROR, "disk on fire")`; the event has `fields["error.kind"] == "std::io::Error"` and `fields["request_id"] == "r9"`; response extensions contain `RequestId("r9")`; a non-internal error with `.with_cause(..)` logs at WARN once and never at ERROR
- [x] T020 [P] [US1] Write `crates/mbr-errors/tests/convert.rs` with `#[cfg(feature = ..)]` modules: `serde_json::from_str::<u8>("x").unwrap_err().into()` → 400 `invalid_json`; `sqlx::Error::RowNotFound.into()` → 404 `not_found`, `sqlx::Error::PoolTimedOut.into()` → 500 `internal`; `reqwest` — build a timeout error by calling a `spawn`ed router that never responds with `Client::builder().timeout(10ms)` → 504 `upstream_timeout`; connect to a closed port → 502 `upstream_unavailable`; axum rejections — a router with `Json<Value>` handler and `Result<_, ApiError>` via `?` on `Json::from_request` with bad body → 400 `invalid_json` and `text/plain` body → 415 `unsupported_media_type`; `Path<u32>` with `/abc` → 400 `invalid_path`; `Query<Q>` with bad query → 400 `invalid_query`

### Implementation for User Story 1

- [x] T021 [US1] Implement `crates/mbr-errors/src/error.rs` (`ApiError`, constructors, `with_request_id`, `with_cause`, `format`, accessors, status clamp with `debug_assert!`, `Display`/`Debug`/`Error`) and `crates/mbr-errors/src/format.rs` (`ErrorFormat`, `set_default_format`/`default_format` `OnceLock`, `ProblemTypes`, `set_problem_types`)
- [x] T022 [US1] Implement `crates/mbr-errors/src/request_id.rs` (`RequestId`, `task_local!`, `scope`, `current`) and `crates/mbr-errors/src/render.rs` (`Rendered`, `render()` building Simple/Problem bodies with fixed key order via two private `Serialize` structs with `skip_serializing_if` on `requestId`, the one-shot `error!`/`warn!`/`debug!` per `contracts/api-error-json.md`)
- [x] T023 [P] [US1] Implement `crates/mbr-errors/src/axum.rs` (`IntoResponse` inserting `RequestId` into response extensions; `From` for `JsonRejection`, `PathRejection`, `QueryRejection` using `body_text()` and `status()`)
- [x] T024 [P] [US1] Implement `crates/mbr-errors/src/convert/mod.rs`, `convert/serde_json.rs` (always), `convert/sqlx.rs` (`#[cfg(feature = "sqlx")]`), `convert/reqwest.rs` (`#[cfg(feature = "reqwest")]`) per the conversions table
- [x] T025 [US1] Run `cargo test -p mbr-errors` (no features), `--features axum`, `--features sqlx`, `--features reqwest`, `--all-features`; `cargo build -p mbr-errors --no-default-features` proves axum is optional; fix `missing_docs`

**Checkpoint**: slam/fathom/offroad (`Simple`) and finops (`Problem`) bodies reproduced byte-for-byte (SC-001).

---

## Phase 5: User Story 3 - Liveness and readiness Kubernetes can trust (Priority: P1)

**Goal**: `mbr-health` core (trait, registry, report, readiness) + `axum` router.

**Independent Test**: `cargo test -p mbr-health --all-features`.

### Tests for User Story 3 (write first, must fail)

- [x] T026 [P] [US3] Write `crates/mbr-health/tests/aggregation.rs` using `StaticCheck` and a test-local `PendingCheck` (`std::future::pending()`), `PanicCheck` (`panic!`), with `#[tokio::test(start_paused = true)]` and `tokio::time::advance` for timeouts: hard `Down("db unreachable")` + soft `Degraded("slow")` → `overall == Down`, `status_code() == 503`, `text() == "db: db unreachable"`; swap hard to `Up` → `Degraded`, 200, `text() == "ok"`; all `Up` → `Up`; soft `Down` alone → `Degraded` 200 and `json()["checks"]["cache"]["status"] == "down"`; `PendingCheck` hard with `.timeout(5s)` → after `advance(5s)` the result is `Down("timeout after 5s")`, 503, text `db: timeout after 5s`, and total elapsed (paused clock) ≤ 5 s + 50 ms; `PanicCheck` hard → `Down("panicked")` and the other check still ran; first failing hard check is the first **registered** one; `#[should_panic(expected = "duplicate")]` for `.hard("db", ..).hard("db", ..)`; `now_fn(|| UNIX_EPOCH + 1_762_353_600s)` → `json()["timestamp"] == "2026-11-05T14:00:00.000Z"`; JSON shape matches `contracts/health-endpoints.md` exactly (`durationMs` integer, `reason` omitted for `up`)
- [x] T027 [P] [US3] Write `crates/mbr-health/tests/readiness.rs`: `Readiness::flags(&["synced","config_applied"])` → `is_ready() == false`, `check().await == Down("not synced")`; `set("synced", true)` → `Down("not config_applied")`; both set → `Up`; `#[should_panic]` on `set("nope", true)`; `max_cycle_age(30s)` with `last_cycle(Instant::now() - 31s)` → `Down("last cycle older than 30s")`, with `- 1s` → `Up`; never recorded → `Down`; `ReadinessCheck::new("sync", r.clone()).name() == "sync"`; a clone observes `set` on the original
- [x] T028 [P] [US3] Write `crates/mbr-health/tests/router.rs` (feature `axum`) with `mbr_testkit_http`: `health_router(checks)` where the only check is `PendingCheck` hard — `get_bytes(&app, "/healthz")` → 200 `ok` within 10 ms measured with `Instant` (no paused time here; the check is never awaited so it cannot block), same for `/health/live`; with `Down` hard check `get_bytes(&app, "/readyz")` → 503, body `db: db unreachable`, `cache-control: no-store`; `/health/ready` identical; `HealthFormat::Json` with `Up` + `Degraded("redis slow")` → 200 and `get_json::<Value>` body `status == "degraded"`, `checks.redis.reason == "redis slow"`, `content-type: application/json`; `Readiness` registered hard: 503 `readiness: not synced` → `set("synced", true)` → 200; `POST /healthz` → 405; router mounts into `Router<AppState>` via `health_router::<AppState>(..)` (compile check)
- [x] T029 [P] [US3] Write `crates/mbr-health/src/check.rs` unit tests (tests module): `Status::as_str()`/`reason()`/`is_up()`; `DynHealthCheck` blanket impl: `Arc<dyn DynHealthCheck>` from `StaticCheck` and `check_dyn().await`

### Implementation for User Story 3

- [x] T030 [US3] Implement `crates/mbr-health/src/check.rs` (`Status`, `HealthCheck`, `DynHealthCheck` + blanket impl, `impl HealthCheck for Arc<dyn DynHealthCheck>`, `StaticCheck`) and `crates/mbr-health/src/report.rs` (`Overall`, `Kind`, `HealthFormat`, `CheckResult`, `Report` with `status_code`, `text`, `json`, `first_hard_failure`; RFC 3339 via `humantime::format_rfc3339_millis`)
- [x] T031 [US3] Implement `crates/mbr-health/src/registry.rs` (`HealthChecks::new() -> HealthChecksBuilder`, `hard`/`soft` with duplicate-name panic, `timeout`, `format`, `now_fn`, `finish`; `run()` with `tokio::spawn` + `tokio::time::timeout` + `join_all`, `JoinError::is_panic` → `Down("panicked")`, `info_span!("health.check", name)` recording `status` and `duration_ms`, aggregation per research R14)
- [x] T032 [P] [US3] Implement `crates/mbr-health/src/readiness.rs` (`Readiness`, `ReadinessInner` with `Vec<(&'static str, AtomicBool)>`, `Mutex<Option<Instant>>`, `max_cycle_age`, `set`/`get`/`last_cycle`/`is_ready`/`unmet`, `impl HealthCheck`, `ReadinessCheck`)
- [x] T033 [US3] Implement `crates/mbr-health/src/axum.rs` (`health_router<S>` with four routes; `/healthz` + `/health/live` constant handler; `/readyz` + `/health/ready` run → `Report` → response with `Cache-Control: no-store` and the format's content type); re-export `health_router` under the feature
- [x] T034 [US3] Run `cargo test -p mbr-health` (core) and `--features axum`; `cargo build -p mbr-health` proves no axum in core (`cargo tree -p mbr-health -e normal | grep -c axum` is 0)

**Checkpoint**: fluxified probes have a contract; `/healthz` never touches dependencies.

---

## Phase 6: User Story 5 - Adapter plugs a dependency into readiness (Priority: P2)

**Goal**: `mbr_health::testkit::assert_check_contract` so adapters in 006–008 have a conformance suite.

**Independent Test**: `cargo test -p mbr-health --test conformance`.

### Tests for User Story 5 (write first, must fail)

- [x] T035 [P] [US5] Write `crates/mbr-health/tests/conformance.rs`: `assert_check_contract(&StaticCheck::up("db")).await` passes; `assert_check_contract(&Readiness::flags(&["a"])).await` passes (a `Down` status is still contract-conformant); `assert_check_contract(&ReadinessCheck::new("sync", r)).await` passes; `#[should_panic(expected = "name")]` for a test-local check with an empty name; `#[should_panic(expected = "did not resolve")]` for `PendingCheck` (uses `start_paused` + `advance(6s)`); a soft-registered `Down` check yields overall `Degraded` and 200 (US5 scenario 1, through `HealthChecks::run()`)

### Implementation for User Story 5

- [x] T036 [US5] Implement `crates/mbr-health/src/testkit.rs` (`pub async fn assert_check_contract<C: HealthCheck>(check: &C)` per `contracts/health-check-trait.md`, including the `Send + Sync + 'static` compile assertion via a private generic fn)
- [x] T037 [US5] Run `cargo test -p mbr-health --all-features`; document in `crates/mbr-health/src/lib.rs` docs how an adapter invokes the helper (doctest with `StaticCheck`)

**Checkpoint**: Principle V propagates; adapters have a one-call conformance test (SC-003).

---

## Phase 7: User Story 2 - GraphQL resolvers surface the same codes (Priority: P2)

**Goal**: feature `graphql` of `mbr-errors`.

**Independent Test**: `cargo test -p mbr-errors --features graphql --test graphql`.

### Tests for User Story 2 (write first, must fail)

- [x] T038 [P] [US2] Write `crates/mbr-errors/tests/graphql.rs`: a `Query` object whose `deny` resolver returns `Err(ApiError::forbidden("forbidden", "nope").extend())` → `Schema::execute("{ deny }")` yields `errors[0].extensions["code"] == "forbidden"`, `["status"] == 403`, message `nope`; inside `request_id::scope(RequestId("g1"))` the extension `requestId == "g1"`; a `boom` resolver returning `Err("stack trace here".into())` → after `graphql::classify(resp)` the message is `internal server error`, `extensions.code == "internal"`, `status == 500`, and `capture_logs().assert_once(Level::ERROR, "stack trace here")`; an already-coded error passes through `classify` unchanged

### Implementation for User Story 2

- [x] T039 [US2] Implement `crates/mbr-errors/src/graphql.rs` (`impl ErrorExtensions for ApiError`, `pub fn classify(Response) -> Response`) and gate it in `lib.rs`
- [x] T040 [US2] Run `cargo test -p mbr-errors --features graphql`; `--all-features` still green

**Checkpoint**: All five stories independently testable.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [ ] T041 [P] Write `docs/guides/errors.md` (Simple vs Problem, codes table, request id flow with the 005 layer, GraphQL classify, how to add a `From` for your own error type) and `docs/guides/health.md` (hard vs soft, timeout, `Readiness` for background syncs, fluxified probe snippet `livenessProbe: httpGet /healthz periodSeconds 30`, `readinessProbe: httpGet /readyz periodSeconds 10`, why no caching)
- [ ] T042 [P] Write crate-level doctests in `crates/mbr-errors/src/lib.rs` (handler returning `Result<Json<_>, ApiError>` with `?` on `serde_json::Error`; `--features axum` doctest), `crates/mbr-health/src/lib.rs` (quickstart `app()` with `--features axum`), `crates/mbr-testkit/src/lib.rs` (`TokenIssuer<C: Clock>` pattern with `FakeClock`), `crates/mbr-testkit-http/src/lib.rs` (echo router + `send_json` + `spawn`/`shutdown`); `cargo test --workspace --all-features --doc` passes
- [ ] T043 [P] Fill the four `README.md` files (purpose, adoption line, wiring example identical to the doctest, link to guide; testkit READMEs keep the "tests only" note, FR-016)
- [ ] T044 Update `apps/example-service/src/main.rs` per research R16: build `Router` with `health_router` (`Readiness` hard + `StaticCheck` soft, `HealthFormat::Json`) and `GET /api/boom` returning `ApiError::internal(..)`; add `apps/example-service/tests/http.rs` using `mbr_testkit_http` asserting `/healthz` 200, `/readyz` 503 → 200 after `set("synced", true)`, `/api/boom` 500 with `code == "internal"` and `capture_logs().assert_once(ERROR, ..)`; add `mbr-errors`/`mbr-health` (`axum`) deps and `mbr-testkit-http` dev-dep to `apps/example-service/Cargo.toml` (no port is bound yet — serving arrives in 005)
- [ ] T045 Run SC-004/SC-005 greps and fix: `grep -rn "ServiceExt::oneshot\|\.oneshot(" crates/*/tests apps/*/tests` returns only `crates/mbr-testkit-http`; `grep -rn "SystemTime::now()\|tokio::time::sleep" crates/*/tests apps/*/tests` returns nothing
- [ ] T046 Run `make check` (`fmt-check lint test deny`); fix `missing_docs`, `clippy::pedantic`/`nursery` findings; confirm `cargo deny` accepts the new dependency licences (`rand_chacha`, `getrandom`, `humantime`, `async-graphql`)
- [ ] T047 Write `crates/mbr-errors/llms.md`, `crates/mbr-health/llms.md`, `crates/mbr-testkit/llms.md`, `crates/mbr-testkit-http/llms.md` per `specs/001-workspace-foundation/contracts/llms-fragment.md` (six sections; `Features` lists every cargo feature: errors `axum sqlx reqwest graphql`, health `axum`, testkits none; `Environment` is "none" for all four; `Wiring example` from quickstart; `Test adapter`: errors → `mbr_testkit_http::capture_logs` + `oneshot`, health → `StaticCheck`/`Readiness`, testkit → `FakeClock`/`FakeRandom`, testkit-http → itself); update `apps/example-service/llms.md`; run `make llms`; commit `llms.txt`/`llms-full.txt`; `make llms-check` passes; add `CHANGELOG.md` `Unreleased` entries for the four crates

---

## Dependencies & Execution Order

### Phase Dependencies

- Phase 1 → Phase 2 (testkit core) → Phase 3 (US4 rest) → {Phase 4 (US1), Phase 5 (US3)} → Phase 6 (US5) → Phase 7 (US2) → Phase 8
- Phase 4 (US1) needs `capture_logs` (T016) for T019 and `oneshot` (T011) for T019/T020
- Phase 5 (US3) needs `oneshot`/`get_json`/`get_bytes` (T011) for T028; core tests T026/T027 need only Phase 1
- Phase 6 (US5) needs T030–T032; Phase 7 (US2) needs T021–T022
- T044 needs T023, T033; T047 needs everything

### User Story Dependencies

- **US4 (P1)**: foundation; no dependency on other stories
- **US1 (P1)**: depends on US4 for its log-and-hide test only
- **US3 (P1)**: depends on US4 for the router tests only; core aggregation tests are independent
- **US5 (P2)**: depends on US3 core (trait + registry)
- **US2 (P2)**: depends on US1 core (`ApiError`, `RequestId`)

### Within Each User Story

- Tests written and failing before implementation
- `check.rs`/`report.rs` before `registry.rs` before `axum.rs`; `error.rs`/`format.rs` before `render.rs` before `axum.rs`/`graphql.rs`
- Core before feature-gated glue

### Parallel Opportunities

- T002–T005; T007–T009; T010 ∥ T011; T013 ∥ T014; T015 ∥ T016; T018–T020; T023 ∥ T024; T026–T029; T032 ∥ T031; T041–T043
- After Phase 3: one developer on US1→US2, another on US3→US5

## Parallel Example: User Story 3

```bash
Task: "Write aggregation tests in crates/mbr-health/tests/aggregation.rs"   # T026
Task: "Write readiness tests in crates/mbr-health/tests/readiness.rs"       # T027
Task: "Write router tests in crates/mbr-health/tests/router.rs"             # T028
Task: "Write check.rs unit tests in crates/mbr-health/src/check.rs"         # T029
```

## Implementation Strategy

### MVP First (US4 + US1 + US3 — the three P1 stories)

1. Phases 1–3: test kit complete (`send_json`, `spawn`, `capture_logs`, `FakeClock`, `FakeRandom`)
2. Phase 4: `ApiError` with both formats and conversions
3. Phase 5: `HealthCheck` + router
4. STOP and VALIDATE: `cargo test --workspace --all-features`; `example-service` HTTP test green

### Incremental Delivery

- US5 (`assert_check_contract`) is ~60 LOC and unblocks 006–008; land right after US3
- US2 (GraphQL) can wait until 010 starts, but is cheap enough to finish here
- Polish: guides, READMEs, doctests, `llms.md`, `make llms`

### Deferred (noted, not lost)

- Request-id **generation** and the `x-request-id` header layer → 005 (`mbr-server`); this feature only defines `RequestId` and the task-local scope
- Binding the example service to a port → 005
- `impl HealthCheck` for real adapters → 006 (OIDC discovery), 007 (Postgres pool), 008 (NATS)

## Notes

- Timeouts are tested with `#[tokio::test(start_paused = true)]` + `tokio::time::advance`; never `sleep`
- `set_default_format`/`set_problem_types` are process-wide `OnceLock`s: tests that call them live in their own integration-test file (one process each) and nothing else in that file relies on the default
- `#![forbid(unsafe_code)]` everywhere; panic isolation is `tokio::spawn` join errors, not `catch_unwind`
- Commit after each phase at minimum; one task per commit where tasks touch the same file
