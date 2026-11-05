# Implementation Plan: HTTP Server, Hardening Layers and SPA Serving

**Branch**: `005-server` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/005-server/spec.md`

## Summary

Three library crates lift the eleven hand-rolled axum bootstraps into one. `mbr-server` owns the accept loop (`serve(listener, router, shutdown)` on hyper-util `auto` with `GracefulShutdown`, header read timeout, `ConnectInfo`, accept back-off), `shutdown_signal()` (SIGTERM + Ctrl-C), `spawn()` for tests, `install_crypto_provider()` and, behind `tls`, a TLS 1.3-only `tokio-rustls` listener with bounded handshakes, a hand-rolled PROXY protocol v2 reader gated by trusted CIDRs, and an HTTPS redirect listener. `mbr-server-layers` owns `Hardening`, the single builder that materialises the agreed tower stack in a fixed order (body limit → load-shed/concurrency → timeout → metrics → trace → security headers → compression → request-id → CORS → origin gate), plus an injectable-clock token-bucket `RateLimitLayer`. `mbr-spa` owns `StaticSite`, a `tower::Service` fallback for Vite `dist` with the finops rules (API-prefix 404 problem bodies, 405, extensionless fallback chain, immutable assets, no-cache HTML, precompressed siblings, traversal/hidden-file rejection). `apps/example-service` becomes the reference wiring (< 60 lines of `main.rs`).

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (workspace pin from 001)

**Primary Dependencies** (verified on crates.io 2026-11-05):

| Crate | Version | Crate / feature | Why |
|---|---|---|---|
| `axum` | 0.8 | all three | `Router`, `MatchedPath`, `ConnectInfo`, `IntoResponse` |
| `tower` | 0.5 (`util`, `limit`, `load-shed`, `timeout`) | layers | `ServiceBuilder`, `LoadShed`, `ConcurrencyLimit`, `Timeout` |
| `tower-http` | 0.7 (`cors`, `compression-br`, `compression-gzip`, `set-header`, `limit`, `fs`, `trace`) | layers, spa | CORS, compression, headers, `ServeDir`/`ServeFile` |
| `hyper` | 1 (`server`, `http1`, `http2`) | server | connection types |
| `hyper-util` | 0.1 (`server-auto`, `server-graceful`, `tokio`, `service`) | server | `auto::Builder`, `GracefulShutdown`, `TowerToHyperService`, `TokioIo`, `TokioTimer` |
| `tokio` | 1 (`net`, `signal`, `time`, `sync`, `macros`, `rt`) | all | runtime, signals, `Semaphore`, `oneshot` |
| `tokio-rustls` | 0.26 (`ring`, no default `aws_lc_rs`) | server `tls` | TLS acceptor |
| `rustls` | 0.23 (`ring`, `tls12` disabled, `std`) | server `tls` | `ServerConfig`, `CryptoProvider::install_default` |
| `rustls-pki-types` | 1 (`pem`) | server `tls` | PEM parsing via `PemObject` (replaces `rustls-pemfile`, see research R8) |
| `ipnet` | 2.12 | server `tls`, layers | trusted CIDRs (type shared with `mbr-config::TlsConfig`) |
| `http`, `http-body`, `http-body-util` | 1 / 1 / 0.1 | all | request/response types, `Limited`, `BodyExt` |
| `bytes` | 1 | server | PROXY header buffer |
| `lru` | 0.14 | layers | bounded rate-limit key store |
| `mime_guess` | 2 | spa | content types for fallback files |
| `percent-encoding` | 2 | spa | path decoding for prefix/hidden checks |
| `secrecy` | 0.10 | server | no secrets held today; `TlsConfig` key paths are paths, not secrets |
| `thiserror` | 2 | all | `ServeError`, `TlsError`, `HardeningError`, `SiteError` |
| `tracing` | 0.1 | all | spans/events |
| `mbr-config` | workspace | server (`tls`), spa (`clap` opt) | `TlsConfig`, `ListenConfig`, `StaticDirConfig`, `StaticDirArgs` |
| `mbr-errors` | workspace | layers, spa | `ApiError` problem bodies, `RequestId` type |
| `mbr-health` | workspace (`axum`) | server (`health`, default on) | `HealthChecks`, `health_router`, `Readiness` |
| `mbr-telemetry` | workspace (`axum`) | server (`telemetry`, default on), layers | `Guard`, `trace_layer()` |
| `mbr-metrics-text` | workspace | layers | request metrics registry (`http_requests_total`, duration histogram) |
| `mbr-testkit` | workspace | layers | `Clock`, `RandomSource` traits (normal dependency; trait-only) |
| dev: `mbr-testkit-http`, `reqwest` 0.13 (`rustls-tls`, no default), `rcgen` 0.14 (self-signed certs), `tempfile`, `insta`, `tokio` (`rt-multi-thread`) | | | |

**Storage**: N/A (filesystem reads for `dist` and PEM files only)

**Testing**: `cargo test -p mbr-server -p mbr-server-layers -p mbr-spa --all-features`; `oneshot` suites via `mbr-testkit-http` for every layer and SPA rule (no ports); real-port tests via `mbr_server::spawn` for drain, TLS and PROXY; `rcgen` self-signed certificates generated in-test; `FakeClock` for rate limit and handshake timeout; example-service SIGTERM integration test (`tests/graceful_shutdown.rs`) sends the signal to a child process.

**Target Platform**: Linux x86_64 (SIGTERM path); compiles on non-Unix with the Ctrl-C-only branch.

**Project Type**: library crates under `crates/` + reference binary under `apps/example-service`

**Performance Goals**: default `Hardening` stack < 50 µs p50 overhead per request (SC-003); drain exits within `drain_timeout`; `StaticSite` stat-based fallback < 1 ms on local disk.

**Constraints**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests; TLS 1.3 only; `tls` compiles out entirely by default (SC-005); no `openssl`/`native-tls` (001 deny gate); every less-secure path (trusting forwarded headers, disabling the origin gate, HTTP redirect off, `require_json` off) is opt-in; `Hardening::apply` is the only way to build the stack so order cannot drift.

**Scale/Scope**: three crates (~3,500 lines incl. tests) + example-service rewrite; replaces bootstrap code in 11 repos.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | These crates *are* the axum/tower adapter layer the constitution names (`mbr-server`); they contain no business logic. TLS is a feature-gated transport; the in-memory adapter is `spawn()` + `oneshot`. `OriginPolicy`, `KeyExtractor`, `Accept` are traits so apps swap behaviour without forking. |
| II. Adoptable in one line | PASS | `serve(listener, Hardening::from_env()?.apply(router), shutdown_signal())`; `Hardening::default()` and `ServeOptions::default()` work with zero env; builders throughout; `llms.md` + doctests. |
| III. Modern Rust, strictly linted | PASS | edition 2024, MSRV 1.99.1, `forbid(unsafe_code)`, `#[non_exhaustive]` thiserror enums with `code()`, `tls`/`health`/`telemetry`/`clap`/`rate-limit` cargo features gate optional deps; runtime knobs via env/builder. |
| IV. Test-first & deterministic | PASS | Layer and SPA suites are `oneshot` with fixtures; `FakeClock` for rate limiting and handshake timeout; `FakeRandom` for request ids; real sockets only on `127.0.0.1:0`; no sleeps (drain tests use a handler gated on a `oneshot` channel). |
| V. Observability & operability | PASS | `serve` wires `/healthz` `/readyz`, flips readiness on shutdown, flushes the telemetry guard last; honours `PORT`, `STATIC_DIR`, `SHUTDOWN_DRAIN_TIMEOUT`; trace/metrics layers from 004; SIGTERM + SIGINT. |
| Workspace layout | PASS | `crates/mbr-server`, `crates/mbr-server-layers`, `crates/mbr-spa`; `apps/example-service` stays a thin binary; guide `docs/guides/server.md`. |
| "New crate needs a documented reason" | PASS | Three crates because: `mbr-server-layers` is usable by services that keep their own accept loop (spec US2 "independently valuable") and must not pull `tokio-rustls`; `mbr-spa` is only needed by services with a frontend and pulls `tower-http/fs` + `mime_guess`. Recorded in research R1. |

Post-design re-check: no violations. Two deviations from the spec's literal signatures are recorded in research (R9 `Hardening::from_env() -> Result`, R14 `StaticSite::new(dir)` with `from_args` behind `clap`) and in Complexity Tracking as "spec deviations", not constitution violations.

## Phase 0: Research

See [research.md](research.md): crate split (R1), accept loop and `ConnectInfo` injection (R2), accept-error back-off (R3), shutdown signal (R4), `Accept` trait so TLS and TCP share `serve` (R5), health/readiness/telemetry sequencing (R6), PROXY protocol hand-rolled v2 (R7), TLS config and PEM parsing (R8), `Hardening` fallibility and `HandleErrorLayer` grouping (R9), body limit semantics (R10), request-id generation (R11), CORS/origin gate (R12), rate limit hand-rolled (R13), `StaticSite` construction and fallback algorithm (R14), cache headers and precompression (R15), example-service shape (R16), `spawn` vs 003's testkit `spawn` (R17).

## Phase 1: Design

- [data-model.md](data-model.md): `ServiceSpec`, `ServeOptions`, `HealthRoutes`, `Accept`, `ServerHandle`, `ServeError`; `TlsListener`, `RedirectListener`, `ProxyHeader`, `TlsError`; `Hardening` + per-layer config structs, layer ordering diagram, `RequestId`, `Csp`, `OriginPolicy`, `RateLimitLayer`, `HardeningError`; `StaticSite`, `SiteError`.
- Contracts: [contracts/serve-api.md](contracts/serve-api.md), [contracts/tls-listener.md](contracts/tls-listener.md), [contracts/hardening-layers.md](contracts/hardening-layers.md), [contracts/spa-semantics.md](contracts/spa-semantics.md).
- [quickstart.md](quickstart.md): the `main.rs` adopters copy.

## Project Structure

### Documentation (this feature)

```text
specs/005-server/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── serve-api.md
│   ├── tls-listener.md
│   ├── hardening-layers.md
│   └── spa-semantics.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/mbr-server/
├── Cargo.toml                   # features: default=["health","telemetry"], health, telemetry, tls
├── README.md
├── llms.md
├── CHANGELOG.md
├── src/
│   ├── lib.rs                   # forbid(unsafe_code), doc header doctest, re-exports
│   ├── spec.rs                  # ServeOptions (from_lookup: SHUTDOWN_DRAIN_TIMEOUT), HealthRoutes [health]
│   ├── error.rs                 # ServeError, Result alias
│   ├── accept.rs                # Accept trait, impl for TcpListener, AcceptBackoff
│   ├── serve.rs                 # serve(), serve_with(), accept loop, drain sequence, ConnectInfo injection
│   ├── signal.rs                # shutdown_signal()
│   ├── spawn.rs                 # spawn(), spawn_with(), ServerHandle
│   ├── crypto.rs                # install_crypto_provider(): real under [tls] (ring), no-op stub otherwise (R8)
│   └── tls/
│       ├── mod.rs               # [tls] TlsListener, TlsAcceptorConfig, TlsError
│       ├── config.rs            # [tls] ServerConfig builder: TLS1.3 only, ALPN, PEM loading
│       ├── proxy.rs             # [tls] PROXY protocol v2 parser (pure fn over &[u8]) + async reader
│       └── redirect.rs          # [tls] RedirectListener (308 to https)
└── tests/
    ├── serve_graceful.rs        # US1: in-flight completes, refuse after shutdown, readiness flip, drain timeout warn
    ├── header_timeout.rs        # US1: silent client dropped after header_read_timeout
    ├── connect_info.rs          # US1: ConnectInfo<SocketAddr> extractor works through serve
    ├── accept_backoff.rs        # unit: delay sequence, connection-kind errors, reset
    ├── signal.rs                # US1: shutdown_signal() resolves on SIGTERM sent to self via `kill -TERM $$` (std::process::Command), logs once
    ├── spawn.rs                 # US5: distinct ports, shutdown, abort-on-drop
    ├── tls_listener.rs          # US4: TLS1.2 rejected, h2 ALPN, handshake semaphore, timeout (FakeClock)
    ├── proxy_v2.rs              # US4: parser vectors, trusted/untrusted peers
    └── redirect.rs              # US4: 308 Location, 400 without Host

crates/mbr-server-layers/
├── Cargo.toml                   # features: default=["rate-limit"], rate-limit
├── README.md
├── llms.md
├── CHANGELOG.md
├── src/
│   ├── lib.rs
│   ├── error.rs                 # HardeningError
│   ├── hardening.rs             # Hardening builder, from_env, apply (the one ordering), nesting detection
│   ├── body_limit.rs            # BodyLimitLayer: Content-Length precheck + Limited, 413 ApiError
│   ├── overload.rs              # load-shed + concurrency + timeout group, HandleErrorLayer mapping (503 Retry-After / 408)
│   ├── metrics.rs               # RequestMetricsLayer over mbr-metrics-text (requests_total, duration histogram), probe skip
│   ├── headers.rs               # SecurityHeaders, Csp builder, HSTS
│   ├── compression.rs           # predicate defaults (NotForContentType)
│   ├── request_id.rs            # RequestIdLayer: 32-hex from RandomSource, extension + echo, idempotent
│   ├── cors.rs                  # CorsConfig from CORS_ALLOWED_ORIGINS / FRONTEND_URL, '*'+credentials rejection
│   ├── origin.rs                # OriginPolicy trait, SameOriginForMutations, OriginGateLayer
│   └── rate_limit.rs            # [rate-limit] RateLimitLayer, KeyExtractor, TokenBucket, LRU store (Clock injected)
└── tests/
    ├── hardening_default.rs     # US2: each layer's observable behaviour through the default stack (oneshot)
    ├── ordering.rs              # US2: order proof (early exits carry only outer layers' headers; idempotent apply)
    ├── request_id.rs            # US2: discard client id, echo, FakeRandom determinism, idempotent nesting
    ├── cors_origin.rs           # US2: preflight, unlisted origin, '*' rejected, SameOriginForMutations cases
    ├── headers.rs               # US2: security headers, Csp builder overrides, HSTS toggle
    ├── overload.rs              # US2: 503 Retry-After 2, 408/504 timeout status
    ├── body_limit.rs            # US2: Content-Length 413, chunked 413, BODY_LIMIT_BYTES=0
    ├── env_docs.rs              # Polish: every env var in hardening.rs appears in docs/guides/server.md
    └── rate_limit.rs            # US2: token bucket with FakeClock, 429 Retry-After, LRU eviction

crates/mbr-spa/
├── Cargo.toml                   # features: default=[], clap
├── README.md
├── llms.md
├── CHANGELOG.md
├── src/
│   ├── lib.rs
│   ├── error.rs                 # SiteError
│   ├── site.rs                  # StaticSite builder (api_prefixes, dir validation), into_service
│   ├── service.rs               # tower::Service impl: method gate, prefix gate, ServeDir, fallback chain, cache headers
│   ├── path.rs                  # normalisation: percent-decode, hidden segment, traversal, extension detection
│   └── args.rs                  # [clap] from_args(&StaticDirArgs)
└── tests/
    ├── spa_rules.rs             # US3: FR-020..026 against committed fixtures (oneshot)
    └── fixtures/                # dist/ (index, about, 404, assets/*.js(.br,.gz), .hidden, docs/index) and dist-no-404/

apps/example-service/
├── Cargo.toml                   # mbr-config(clap,figment), mbr-telemetry(otlp-http,axum,json), mbr-server, mbr-server-layers, mbr-spa, mbr-health, mbr-errors
├── llms.md
├── src/main.rs                  # < 60 lines: args → telemetry → router → Hardening → StaticSite → serve
└── tests/
    ├── graceful_shutdown.rs     # SC-002: child process, in-flight 2 s request, SIGTERM, exit 0 < 3 s
    └── telemetry_degrades.rs    # SC-004 (from 004 T046): bad OTLP endpoint, /healthz answers

docs/guides/server.md            # env vars (PORT, SHUTDOWN_DRAIN_TIMEOUT, BODY_LIMIT_BYTES, CONCURRENCY_LIMIT, REQUEST_TIMEOUT_SECS, REQUEST_TIMEOUT_STATUS, HSTS, CSP, CORS_ALLOWED_ORIGINS, FRONTEND_URL, RATE_LIMIT_RPS/BURST, STATIC_DIR, TLS_*), layer order, migration notes for bopomofo/offroad
```

**Structure Decision**: Three library crates under `crates/` plus the reference binary. `mbr-server` depends on `mbr-server-layers` only in dev (tests); the dependency arrows are `example-service → {server, layers, spa}`, `layers → {errors, telemetry, metrics-text, testkit}`, `spa → {errors, config}`, `server → {health, telemetry, config(tls)}`, so each crate is adoptable alone.

## Complexity Tracking

| Deviation (from spec text, not constitution) | Why Needed | Simpler Alternative Rejected Because |
|---|---|---|
| `Hardening::from_env() -> Result<Hardening, HardeningError>` instead of infallible | `CORS_ALLOWED_ORIGINS="*"` with credentials and unparsable numbers must fail at startup (spec edge case) | Panicking or silently ignoring bad env contradicts the 002 exit-code convention |
| `StaticSite::new(dir)` + `from_config(&StaticDirConfig)` + `from_args(&StaticDirArgs)` behind `clap` | 002's `StaticDirArgs` is clap-gated; making `mbr-spa` require clap would force the CLI parser into every frontend-serving library | A single `new(&StaticDirArgs)` as written would make `clap` a hard dependency |
| `serve` generic over `impl Accept` rather than concrete `TcpListener` | TLS (`TlsListener`) and plain TCP must share one accept loop | Duplicating the loop for TLS is the drift the feature exists to remove |
