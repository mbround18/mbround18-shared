# Implementation Plan: API Errors, Health Probes and HTTP Test Kit

**Branch**: `003-errors-health-testkit` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/003-errors-health-testkit/spec.md`

## Summary

Four small crates that every later HTTP crate and adapter builds on. `mbr-errors` defines `ApiError` (status, stable `code`, user-safe message, optional request id, hidden cause) rendered as either `{"error",code,requestId}` or RFC 7807 `application/problem+json`, with log-and-hide for internal causes, feature-gated `From` impls (`sqlx`, `reqwest`, axum rejections) and an `async-graphql` `ErrorExtensions` + `classify` hook. `mbr-health` defines the `HealthCheck` trait + `Status`, the `HealthChecks` registry (hard/soft, per-check timeout, panic isolation, text or JSON), the atomics-backed `Readiness` handle, an in-memory `StaticCheck`, a `testkit::assert_check_contract` conformance helper, and — behind feature `axum` — `health_router` serving `/healthz`, `/health/live`, `/readyz`, `/health/ready`. `mbr-testkit` holds the runtime-agnostic `Clock`/`RandomSource` traits with deterministic fakes; `mbr-testkit-http` lifts slam's `oneshot`/`send_json`/`get_json`/`get_bytes` helpers, nats-map's `spawn() -> ServerHandle` real-port harness and a `capture_logs()` tracing layer.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024

**Primary Dependencies** (workspace-pinned):
- `mbr-errors`: `http = "1"`, `serde = "1"`, `serde_json = "1"`, `thiserror = "2"`, `tracing = "0.1"`, `tokio = "1"` (`rt` for `task_local!`); features: `axum = "0.8"`, `sqlx = "0.8"` (no runtime features), `reqwest = "0.12"` (default-features false), `graphql` → `async-graphql = "7"`
- `mbr-health`: `tokio = "1"` (`rt`, `time`, `macros`), `futures = "0.3"` (`join_all`), `tracing = "0.1"`, `serde = "1"`, `serde_json = "1"`, `humantime = "2"` (RFC 3339 timestamp); feature `axum` → `axum = "0.8"`, `http = "1"`
- `mbr-testkit`: `rand_core = "0.9"`, `rand_chacha = "0.9"`, `getrandom = "0.3"`; no async, no tokio
- `mbr-testkit-http`: `axum = "0.8"`, `tower = "0.5"` (`util`), `http = "1"`, `http-body-util = "0.1"`, `bytes = "1"`, `serde = "1"`, `serde_json = "1"`, `tokio = "1"` (`net`, `rt`, `sync`, `macros`), `tracing = "0.1"`, `tracing-subscriber = "0.3"` (`registry`)
- dev: `tokio` (`rt-multi-thread`, `macros`), `tracing-subscriber`, `reqwest` (feature tests), `sqlx` (feature tests, `runtime-tokio`), `async-graphql` (feature tests)

**Storage**: N/A

**Testing**: `cargo test --workspace --all-features`; each crate has `tests/` integration tests written first; `mbr-health` conformance helper exercised against `StaticCheck`, `Readiness` and a test-local panicking check; `mbr-testkit-http` tests use its own helpers against a tiny echo `Router`; `LogCapture` asserts the exactly-once error log. No sleeps: timeouts are tested with `tokio::time::pause()` + `advance` and a check whose future is `std::future::pending()`.

**Target Platform**: Linux servers; `mbr-testkit` is also `wasm32`-friendly (no tokio) for later contract crates.

**Project Type**: Four library crates under `crates/`.

**Performance Goals**: `/healthz` < 1 ms p99 under `oneshot` (SC-002); `/readyz` ≤ `timeout + 50 ms`; `ApiError` rendering allocation-light (`Cow<'static, str>` codes and messages).

**Constraints**: `#![forbid(unsafe_code)]` everywhere (panic isolation via `tokio::spawn` join errors, not `catch_unwind`); no `unwrap` outside tests (test-kit helpers panic deliberately with readable messages — they *are* test code); default features empty on `mbr-errors` and `mbr-health`; `mbr-health` core has no axum dependency.

**Scale/Scope**: ~2.2k LOC across four crates + ~1.5k LOC tests; 11 error codes, 4 probe routes, 2 fake traits.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-health` core (trait, registry, aggregation, `Report` rendering) has no axum; router is the `axum` feature. `mbr-errors` core renders to `(StatusCode, HeaderValue, String)` with `IntoResponse` under `axum`. In-memory adapters: `StaticCheck`, `Readiness`, `FakeClock`, `FakeRandom`. |
| II. Adoptable in one line | PASS | `health_router(HealthChecks::new().hard("db", pool).finish())`; `ApiError::internal(e)`; doctests + `llms.md` per crate. Builder-first with defaults (5 s timeout, `Text`, `Simple`). |
| III. Modern Rust, strictly linted | PASS | RPITIT `HealthCheck::check` with `Send` future; `DynHealthCheck` only at the `Arc<dyn>` boundary; `Cow<'static, str>`; `OnceLock` for process-wide format; no `async_trait`. |
| IV. Test-first & deterministic | PASS | `FakeClock`/`FakeRandom` are this feature's product; health timeouts tested with paused tokio time; `assert_check_contract` is the conformance suite adapters 006–008 invoke. |
| V. Observability & operability | PASS | `health.check{name}` spans with `status`/`duration_ms`; `tracing::error!` exactly once per internal error with `error.kind` + `request_id`; probe paths match fluxified (`/healthz` 30 s, `/readyz` 10 s). |
| Workspace layout | PASS | Four crates under `crates/`; `mbr-testkit*` are libraries (test-only by documentation, not by location). |
| "New crate needs a documented reason" | PASS | `mbr-testkit` vs `mbr-testkit-http`: non-HTTP crates (storage, events) need fakes without axum (spec Assumptions). `mbr-errors` vs `mbr-health`: independent adoption (a job runner wants health, not HTTP errors). |

Post-design re-check: PASS. Complexity Tracking records the `tokio` dependency in `mbr-errors` and the timestamp injection choice.

## Phase 0: Research

See [research.md](research.md). Key decisions: request id via `RequestId` request extension + tokio task-local scope, because `IntoResponse` cannot see response extensions (R2); `serde_json` is a required dependency of `mbr-errors` so no `serde_json` feature exists (R4); `error.kind` is the cause's `type_name` captured at `internal()` (R3); `mbr-health` injects `now` as a `fn() -> SystemTime` instead of depending on `mbr-testkit` (R7); panic isolation through `tokio::spawn` (R8); `RequestBuilderExt` + `send()` instead of `headers: Option<..>` parameters (R10); `LogCapture` uses `tracing::subscriber::set_default` (R11).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `ApiError`, `ErrorFormat`, `ProblemTypes`, `RequestId`, codes table; `HealthCheck`, `Status`, `HealthChecks`, `Report`, `Readiness`; `Clock`, `RandomSource`; `ServerHandle`, `LogCapture`.

### Contracts

- [contracts/api-error-json.md](contracts/api-error-json.md): both wire formats byte-for-byte, codes, status mapping, logging.
- [contracts/health-endpoints.md](contracts/health-endpoints.md): routes, aggregation, text and JSON bodies, headers, timing.
- [contracts/health-check-trait.md](contracts/health-check-trait.md): the trait adapters implement and the conformance helper.
- [contracts/testkit-api.md](contracts/testkit-api.md): every public fn/trait of `mbr-testkit` and `mbr-testkit-http`.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/003-errors-health-testkit/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── api-error-json.md
│   ├── health-endpoints.md
│   ├── health-check-trait.md
│   └── testkit-api.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                              # + workspace deps: axum, tower, http, http-body-util, bytes, serde_json, futures, humantime,
                                        #   rand_core, rand_chacha, getrandom, tracing-subscriber, async-graphql, sqlx, reqwest, tokio features
crates/mbr-errors/
├── Cargo.toml                          # features: default=[], axum, sqlx, reqwest, graphql
├── README.md
├── llms.md
├── src/
│   ├── lib.rs                          # #![forbid(unsafe_code)], doctest, re-exports
│   ├── error.rs                        # ApiError, constructors, codes, status clamp, Display/Error impls
│   ├── format.rs                       # ErrorFormat, set_default_format/default_format (OnceLock), ProblemTypes registry
│   ├── render.rs                       # core rendering: body JSON for Simple/Problem, content-type, log-once
│   ├── request_id.rs                   # RequestId(String) extension type + task-local scope helpers
│   ├── axum.rs                         # [axum] IntoResponse, From<JsonRejection|PathRejection|QueryRejection>
│   ├── convert/
│   │   ├── mod.rs
│   │   ├── serde_json.rs               # From<serde_json::Error> (always on)
│   │   ├── sqlx.rs                     # [sqlx] From<sqlx::Error>
│   │   └── reqwest.rs                  # [reqwest] From<reqwest::Error>
│   └── graphql.rs                      # [graphql] ErrorExtensions impl, classify()
└── tests/
    ├── render.rs                       # US1: Simple/Problem bodies, request id present/absent, clamp
    ├── internal.rs                     # US1: log-and-hide exactly once (uses mbr-testkit-http LogCapture)
    ├── convert.rs                      # US1: sqlx/reqwest/serde_json/axum rejection mappings (cfg per feature)
    └── graphql.rs                      # US2: ErrorExtensions + classify through Schema::execute
crates/mbr-health/
├── Cargo.toml                          # features: default=[], axum
├── README.md
├── llms.md
├── src/
│   ├── lib.rs
│   ├── check.rs                        # HealthCheck trait, Status, DynHealthCheck + blanket impl, StaticCheck
│   ├── registry.rs                     # HealthChecks builder, Kind {Hard, Soft}, run() -> Report, timeout, panic isolation, spans
│   ├── report.rs                       # Report, CheckResult, Overall {Up, Degraded, Down}, HealthFormat, text/json rendering
│   ├── readiness.rs                    # Readiness, ReadinessCheck, flags, last_cycle, max_cycle_age
│   ├── testkit.rs                      # assert_check_contract()
│   └── axum.rs                         # [axum] health_router<S>()
└── tests/
    ├── aggregation.rs                  # US3/US5: hard/soft/degraded/timeout/panic/duplicate-name
    ├── readiness.rs                    # US3: flags, last_cycle, as HealthCheck
    ├── router.rs                       # US3: [axum] routes, bodies, headers, aliases, healthz never runs checks
    └── conformance.rs                  # US5: assert_check_contract over StaticCheck + Readiness
crates/mbr-testkit/
├── Cargo.toml                          # publish = true; README says tests only
├── README.md
├── llms.md
├── src/
│   ├── lib.rs
│   ├── clock.rs                        # Clock, SystemClock, FakeClock
│   └── random.rs                       # RandomSource, OsRandom, FakeRandom
└── tests/
    ├── clock.rs                        # US4: advance/set/shared state/instant monotonic
    └── random.rs                       # US4: seed determinism, dyn-compat
crates/mbr-testkit-http/
├── Cargo.toml
├── README.md
├── llms.md
├── src/
│   ├── lib.rs
│   ├── oneshot.rs                      # oneshot, send, send_json, get_json, get_bytes, request(), RequestBuilderExt, 16 MiB cap
│   ├── spawn.rs                        # spawn, spawn_with, ServerHandle
│   └── logs.rs                         # capture_logs, LogCapture, CapturedEvent
└── tests/
    ├── oneshot.rs                      # US4: echo router round-trips, panic message on type mismatch, headers via builder
    ├── spawn.rs                        # US4: real port, url(), shutdown resolves, drop aborts
    └── logs.rs                         # US4: capture levels/fields
docs/guides/
├── errors.md                           # choosing Simple vs Problem, codes table, request id, GraphQL
└── health.md                           # registering checks, hard vs soft, probe manifest snippet (fluxified values)
apps/example-service/
├── llms.md                             # updated wiring reference
└── src/main.rs                         # mounts health_router with a StaticCheck + Readiness; one route returning ApiError
```

**Structure Decision**: Four crates as the spec names them. `mbr-errors` and `mbr-health` keep their axum glue as a feature (not a fifth/sixth crate) because the glue is < 150 LOC each and shares private rendering code. `mbr-testkit-http` depends on `mbr-testkit` only for re-export convenience (`pub use mbr_testkit::*`), so HTTP tests import one crate.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| `mbr-errors` depends on `tokio` (`rt`) with no features enabled | `IntoResponse` has no access to the request; FR-004's request id must travel from the 005 layer to the error body through a `tokio::task_local!` scope | Response-extension reading (spec wording) is impossible inside `IntoResponse`; forcing every handler to call `.with_request_id()` defeats `?` conversions; a `thread_local!` breaks under work-stealing |
| `mbr-health` takes `now: fn() -> SystemTime` instead of `mbr_testkit::Clock` | Spec FR-016 declares `mbr-testkit` a test-only dev-dependency crate; a production crate must not depend on it, yet the JSON `timestamp` must be injectable for deterministic tests | Depending on `mbr-testkit` contradicts its README; `SystemTime::now()` hard-coded violates SC-005 |
