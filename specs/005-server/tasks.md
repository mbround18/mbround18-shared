# Tasks: HTTP Server, Hardening Layers and SPA Serving

**Input**: Design documents from `/specs/005-server/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md. Features 001-004 merged (`mbr-config`, `mbr-errors`, `mbr-health`, `mbr-testkit`, `mbr-testkit-http`, `mbr-telemetry`, `mbr-metrics-text` available in the workspace).

**Tests**: Requested by the spec and the constitution (test-first; integration tests through `mbr-testkit-http`). Every test task precedes the implementation it covers and must fail first.

## Format: `[ID] [P?] [Story] Description`

## Phase 1: Setup (Shared Infrastructure)

- [ ] T001 Create `crates/mbr-server/Cargo.toml` (workspace-inherited fields, `lints.workspace = true`, deps per plan.md table, features `default = ["health", "telemetry"]`, `health`, `telemetry`, `tls` (optional `tokio-rustls`, `rustls`, `rustls-pki-types`, `ipnet`), dev-deps `mbr-testkit-http`, `reqwest`, `rcgen`, `tempfile`) and `src/lib.rs` with crate docs + `#![forbid(unsafe_code)]` module skeleton
- [ ] T002 [P] Create `crates/mbr-server-layers/Cargo.toml` (features `default = ["rate-limit"]`, `rate-limit` → optional `lru`; deps tower, tower-http `cors,compression-gzip,compression-br,set-header`, mbr-errors, mbr-config, mbr-telemetry `axum`, mbr-metrics-text, mbr-testkit; dev-deps mbr-testkit-http, insta) and `src/lib.rs` skeleton
- [ ] T003 [P] Create `crates/mbr-spa/Cargo.toml` (features `default = []`, `clap` → `mbr-config/clap`; deps tower, tower-http `fs`, mime_guess, percent-encoding, mbr-errors, mbr-config; dev-deps mbr-testkit-http) and `src/lib.rs` skeleton
- [ ] T004 [P] Add the new workspace deps to root `Cargo.toml` `[workspace.dependencies]` (hyper-util 0.1 with `server-auto,server-graceful,tokio,service`, tokio-rustls 0.26 `default-features = false, features = ["ring"]`, rustls 0.23 `default-features = false, features = ["ring","std"]`, rustls-pki-types `pem`, ipnet, lru, mime_guess, percent-encoding, rcgen, reqwest 0.13 `rustls-tls,http2`) and verify `make lint` still passes with the three empty crates
- [ ] T005 [P] Create `crates/mbr-spa/tests/fixtures/dist/` and `dist-no-404/` per `contracts/spa-semantics.md` (generate `.br`/`.gz` siblings with `brotli`/`gzip` CLI once; commit the bytes)

## Phase 2: Foundational (Blocking Prerequisites)

- [ ] T006 Write `crates/mbr-server/src/error.rs`: `ServeError` with `code()` and `From<ServeError> for StartError` per data-model.md; unit tests for code strings and exit-code mapping
- [ ] T007 [P] Write `crates/mbr-server-layers/src/error.rs`: `HardeningError` + `From` for `StartError`; unit tests
- [ ] T008 [P] Write `crates/mbr-spa/src/error.rs`: `SiteError` + `From` for `StartError`; unit tests
- [ ] T009 Write `crates/mbr-server/src/accept.rs`: `Accept` trait, `impl Accept for TcpListener`, `AcceptBackoff` pure state machine with unit tests (`tests/accept_backoff.rs` or inline `#[cfg(test)]`): delay sequence, connection-kind errors → `None`, reset on success, EMFILE message
- [ ] T010 [P] Write `crates/mbr-server/src/crypto.rs`: `install_crypto_provider()` real under `tls` (ring, ignore already-installed), no-op otherwise

**Checkpoint**: three crates compile, error types and accept primitives unit-tested.

## Phase 3: User Story 1 - Boot a hardened service in one call (P1)

**Goal**: `serve`, `serve_with`, `shutdown_signal`, `ServeOptions`, `HealthRoutes`, graceful drain with readiness and telemetry sequencing.
**Independent test**: `cargo test -p mbr-server` — `serve_graceful`, `header_timeout`, `signal` green.

- [ ] T011 [US1] Write failing integration test `crates/mbr-server/tests/serve_graceful.rs` per `contracts/serve-api.md` obligations 1-2 (in-flight completes, new connection refused, `Ok(())`, `/readyz` flips, drain timeout warn with `tokio::time::pause`, `capture_logs` for the `listening`/`draining`/`stopped` lines)
- [ ] T012 [P] [US1] Write failing test `crates/mbr-server/tests/header_timeout.rs` (silent client dropped after `header_read_timeout`, next connection works)
- [ ] T013 [P] [US1] Write failing test `crates/mbr-server/tests/signal.rs` (`#[cfg(unix)]`: `shutdown_signal()` resolves after `std::process::Command::new("kill").args(["-TERM", &pid])`; log line `signal = "SIGTERM"` captured)
- [ ] T014 [P] [US1] Write failing test `crates/mbr-server/tests/connect_info.rs` (handler with `ConnectInfo<SocketAddr>` extractor returns the client ip through `serve`)
- [ ] T015 [US1] Implement `crates/mbr-server/src/spec.rs`: `ServeOptions` (defaults, builders, `from_lookup` reading `SHUTDOWN_DRAIN_TIMEOUT`) and `HealthRoutes` (feature `health`; `Readiness` flag `serving`, merges `mbr_health::health_router`)
- [ ] T016 [US1] Implement `crates/mbr-server/src/serve.rs`: accept loop with hyper-util `auto::Builder` + `GracefulShutdown`, per-connection `MapRequest` inserting `ConnectInfo`, `AcceptBackoff`, header read timeout, shutdown sequence (serving=false → stop → drain ≤ timeout → hooks → telemetry guard), `info!/warn!` lines exactly as the contract names them
- [ ] T017 [US1] Implement `crates/mbr-server/src/signal.rs`: `shutdown_signal()` (ctrl_c + SIGTERM on unix, `pending()` elsewhere; registration error → `error!` and that arm pends)
- [ ] T018 [US1] Make T011-T014 pass; run `cargo test -p mbr-server` and `cargo clippy -p mbr-server --all-features -- -D warnings`

**Checkpoint**: US1 complete — an adopter can call `serve(listener, router, shutdown_signal())`.

## Phase 4: User Story 2 - Hardening defaults in one layer stack (P1)

**Goal**: `Hardening::default()/from_env()/apply()` producing the frozen layer order with body limit, overload, timeout, metrics, trace, security headers, compression, request id, CORS, origin gate, opt-in rate limit.
**Independent test**: `cargo test -p mbr-server-layers`.

- [x] T019 [US2] Write failing test `crates/mbr-server-layers/tests/hardening_default.rs` covering every row of the responses table in `contracts/hardening-layers.md` via `mbr_testkit_http::oneshot`
- [x] T020 [P] [US2] Write failing test `crates/mbr-server-layers/tests/ordering.rs` (probe handler asserts extension/header state; early-exit responses carry exactly the headers of the layers outside them; double `apply` does not duplicate `x-request-id`)
- [x] T021 [P] [US2] Write failing test `crates/mbr-server-layers/tests/request_id.rs` (`FakeRandom::from_seed(7)` → fixed id; inbound `x-request-id` not echoed; `RequestId` in handler and in `ApiError` body)
- [x] T022 [P] [US2] Write failing test `crates/mbr-server-layers/tests/cors_origin.rs` (env parsing incl. `*` and malformed rejection; preflight headers; origin gate table incl. `exempt_paths`, `require_json=false`)
- [x] T023 [P] [US2] Write failing test `crates/mbr-server-layers/tests/headers.rs` (default header set; handler CSP not overwritten; `HSTS=true`; `Csp::strict().script_src(..)` exact rendering via `insta`)
- [x] T024 [P] [US2] Write failing tests `crates/mbr-server-layers/tests/overload.rs` and `tests/body_limit.rs` (503 `Retry-After: 2`; 408 default / 504 via env with paused clock; Content-Length 413 without body read; chunked 413; `BODY_LIMIT_BYTES=0`)
- [x] T025 [P] [US2] Write failing test `crates/mbr-server-layers/tests/rate_limit.rs` (`FakeClock`: burst 3 → 429 `Retry-After: 1` → advance → 200; LRU eviction; `IpKey`/`HeaderKey`)
- [x] T026 [US2] Implement `crates/mbr-server-layers/src/body_limit.rs` (`BodyLimitLayer`: Content-Length precheck → 413 `ApiError`, else `Limited`; `DefaultBodyLimit::disable()` applied in `apply`)
- [x] T027 [P] [US2] Implement `crates/mbr-server-layers/src/overload.rs` (`HandleErrorLayer` error mapper: `Overloaded` → 503 + `Retry-After: 2`, `Elapsed` → configured status, other → 500; `warn!` line per contract) and `timeout_status` validation
- [x] T028 [P] [US2] Implement `crates/mbr-server-layers/src/request_id.rs` (`RequestIdLayer<R: RandomSource>`: 16 bytes → 32 hex, strip inbound, insert `mbr_errors::RequestId` idempotently, response header + response extension)
- [x] T029 [P] [US2] Implement `crates/mbr-server-layers/src/headers.rs` (`SecurityHeaders`, `Csp` builder, `SecurityHeadersLayer` if-not-present; `CSP` env override validated as `HeaderValue`)
- [x] T030 [P] [US2] Implement `crates/mbr-server-layers/src/cors.rs` (`Origin` FromStr, `CorsConfig::from_lookup` with `CORS_ALLOWED_ORIGINS`/`FRONTEND_URL`, wildcard rejection, `layer()` with the exact header set) and `src/origin.rs` (`OriginPolicy`, `OriginContext`, `Decision`, `SameOriginForMutations`, `OriginGateLayer`)
- [x] T031 [P] [US2] Implement `crates/mbr-server-layers/src/compression.rs` (thin wrapper over `CompressionLayer` with gzip+br, `SizeAbove(1024)`, `NotForContentType` image/video/encoded) and `src/metrics.rs` (`RequestMetricsLayer` with bounded `method`×`status_class` families, probe/metrics path skip)
- [x] T032 [P] [US2] Implement `crates/mbr-server-layers/src/rate_limit.rs` (feature `rate-limit`: `TokenBucket::try_take`, `RateLimitLayer<K, C>`, `IpKey`, `HeaderKey`, `lru` bounded map, 429 + `Retry-After`)
- [x] T033 [US2] Implement `crates/mbr-server-layers/src/hardening.rs` (`Hardening` struct, defaults, `from_lookup` env table, builders, `apply` assembling the frozen order with `ServiceBuilder`; `trace_layer` from `mbr_telemetry`); export everything from `lib.rs`
- [x] T034 [US2] Make T019-T025 pass; `cargo test -p mbr-server-layers --all-features` and `--no-default-features`; clippy clean

**Checkpoint**: US2 complete — `Hardening::from_env()?.apply(router)` works standalone (no `mbr-server` dependency).

## Phase 5: User Story 3 - Serve a SPA with correct fallback rules (P2)

**Goal**: `StaticSite` implementing the decision table and cache classes.
**Independent test**: `cargo test -p mbr-spa --all-features`.

- [x] T035 [US3] Write failing test `crates/mbr-spa/tests/spa_rules.rs` covering both tables in `contracts/spa-semantics.md` (both fixtures; HEAD; `.br`/plain; `/api`,`/api/`,`/api/x`,`/apix`; traversal; startup errors `NotADirectory`/`MissingIndex`/`InvalidPrefix`; `try_from_args` `Ok(None)` with a `tempfile` cwd)
- [x] T036 [US3] Implement `crates/mbr-spa/src/path.rs` (`classify()` pure: percent-decode, Hidden/Traversal/Api/Asset/Extensionless; inline unit table)
- [x] T037 [US3] Implement `crates/mbr-spa/src/site.rs` (`StaticSite` construction, canonicalisation, `index.html` check, builders) and `src/args.rs` (feature `clap`: `from_args`, `try_from_args`)
- [x] T038 [US3] Implement `crates/mbr-spa/src/service.rs` (`SiteService`: 405 → hidden 404 → api 404 → `ServeDir` precompressed → extension 404 → `<path>.html` → `404.html`(404) → `index.html`; cache-class headers; `no-store` on problem/405; symlink-escape check)
- [x] T039 [US3] Make T035 pass; clippy clean with and without `clap`

**Checkpoint**: US3 complete.

## Phase 6: User Story 4 - Terminate TLS 1.3 in-process (P2)

**Goal**: `TlsAcceptorConfig`, `TlsListener` (Accept impl), PROXY v2, `RedirectListener`; `tls` compiles out.
**Independent test**: `cargo test -p mbr-server --features tls`; `cargo tree` grep for rustls without the feature prints 0.

- [ ] T040 [US4] Write failing unit tests `crates/mbr-server/tests/proxy_v2.rs` (byte vectors: IPv4, IPv6, LOCAL, TLV header, v1 text → `V1NotSupported`, bad signature, truncated → `Incomplete { need }`, oversize) 
- [ ] T041 [P] [US4] Write failing test `crates/mbr-server/tests/tls_listener.rs` (rcgen cert; TLS 1.3 200; TLS 1.2 fails; h2 via ALPN; handshake timeout with paused clock; `max_concurrent_handshakes(1)` queues) per `contracts/tls-listener.md` obligations 1-3
- [ ] T042 [P] [US4] Write failing integration cases in `crates/mbr-server/tests/proxy_v2.rs` (trusted CIDR + v2 header → `ConnectInfo` = header source; untrusted → closed; trusted without header → closed) and `tests/redirect.rs` (308 table, Host port dropped, 400 without Host)
- [ ] T043 [US4] Implement `crates/mbr-server/src/tls/proxy.rs` (`parse_v2`, `ProxyHeader`, `Parsed`, `ProxyError`, `read_proxy_header`, safe `PrefixedIo<S>`)
- [ ] T044 [P] [US4] Implement `crates/mbr-server/src/tls/config.rs` (`TlsAcceptorConfig`: PEM via `rustls_pki_types::pem`, `from_config(&TlsConfig)`, `build()` → TLS 1.3 only, ring, ALPN, `max_early_data_size = 0`; `TlsError`)
- [ ] T045 [US4] Implement `crates/mbr-server/src/tls/mod.rs` (`TlsListener::new/bind`, `impl Accept`: semaphore → trusted-peer check → PROXY read → handshake under one timeout; `debug!` on failure and continue) and `src/tls/redirect.rs` (`RedirectListener`)
- [ ] T046 [US4] Make T040-T042 pass; add CI step to `.github/workflows/ci.yml` and `templates/ci.yml`: `cargo tree -p mbr-server -e normal --no-default-features --features health,telemetry | grep -c rustls` must be `0` (SC-005); `cargo test -p mbr-server --all-features`

**Checkpoint**: US4 complete.

## Phase 7: User Story 5 - Spawn the real server in tests (P3)

- [ ] T047 [US5] Write failing test `crates/mbr-server/tests/spawn.rs` (`spawn` → `url("/api/hello")` → 200 → `shutdown().await` Ok; `Drop` without shutdown does not hang the runtime; `spawn_with` custom drain)
- [ ] T048 [US5] Implement `crates/mbr-server/src/spawn.rs` (`spawn`, `spawn_with`, `ServerHandle` with `addr/url/shutdown/Drop`) and make T047 pass
- [ ] T049 [P] [US5] Update `crates/mbr-testkit-http/src/lib.rs` docs (003) to point at `mbr_server::spawn` for tests needing the production loop (drain, header timeout, TLS); no code change

## Phase 8: Example service, docs and polish

- [ ] T050 Rewrite `apps/example-service/src/main.rs` per research R16 (≤ 60 lines; `ListenArgs` + `StaticDirArgs` + `OtelArgs`, `check-config` subcommand, `/api/hello`, `HealthRoutes`, `Hardening::from_env`, `StaticSite::try_from_args`, `serve_with`); update `apps/example-service/Cargo.toml` deps and `llms.md` wiring section to the same text
- [ ] T051 [P] Write `apps/example-service/tests/graceful_shutdown.rs` (spawn the binary with `assert_cmd`/`std::process`, open a slow request, send SIGTERM, assert the response completes and exit code 0 within 5 s) and `tests/telemetry_degrades.rs` (`OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:1` → process starts, `/api/hello` 200, one `warn!` line; FR-028)
- [ ] T052 [P] Add `mbr-server/src/lib.rs` `no_run` doctest containing the quickstart wiring verbatim; `cargo test --doc -p mbr-server`
- [ ] T053 [P] Write `docs/guides/server.md` (env table union of `serve-api.md` + `hardening-layers.md`; layer order diagram; TLS/PROXY/redirect setup; SPA decision table; "why 408" note; opt-out list) and drift test `crates/mbr-server-layers/tests/env_docs.rs` asserting every env var name in `hardening.rs` appears in the guide
- [ ] T054 Write `crates/mbr-server/llms.md`, `crates/mbr-server-layers/llms.md`, `crates/mbr-spa/llms.md` per `specs/001-workspace-foundation/contracts/llms-fragment.md` (six H2 sections in order; every cargo feature listed; wiring code fence; test adapter = `mbr_server::spawn` / `mbr_testkit_http::oneshot` / fixture dir); run `make llms` and `make llms-check`; update `CHANGELOG.md` Unreleased
- [ ] T055 Run the batch gate once: `make check` (fmt, lint all features, test, deny, llms-check) and `make docker` for `example-service`; confirm the image size and that `cargo tree` rustls check is in CI

## Dependencies & Execution Order

- Phase 1 → Phase 2 → Phase 3 (US1) → Phase 4 (US2) ∥ Phase 5 (US3) ∥ Phase 6 (US4) → Phase 7 (US5) → Phase 8.
- US2, US3 and US4 are independent of each other; US2 and US3 do not depend on `mbr-server` at all and can start right after Phase 2.
- US4 depends on T009 (`Accept`) and T016 (`serve`) for integration tests; T043/T044 (parser, config) can start after Phase 2.
- US5 depends on T016.
- T050 depends on US1-US3 (TLS optional). T054 depends on everything else except T055.
- Within each story, test tasks (`tests/*.rs`) precede implementation and must be observed failing.

## Parallel example (Phase 4)

T019-T025 (seven test files) in parallel → T026-T032 (seven modules) in parallel → T033 (assembly) → T034.

## Implementation Strategy

- **MVP** = Phases 1-4 (US1 + US2): a service boots with `serve` and `Hardening`, graceful shutdown and the frozen layer order verified. Ship as one PR with the CI slice `cargo test -p mbr-server -p mbr-server-layers`.
- **Increment 2** = US3 + US5 + example-service rewrite (Phase 5, 7, T050-T052).
- **Increment 3** = US4 TLS (Phase 6) with the `cargo tree` CI gate.
- Polish (T053-T055) closes the feature. Commit after each checkpoint at minimum.

## Verification slices (per CLAUDE.md "minimum viable verification")

| Changed path | Slice |
|---|---|
| `crates/mbr-server/**` | `cargo clippy -p mbr-server --all-features -- -D warnings && cargo test -p mbr-server --all-features` |
| `crates/mbr-server-layers/**` | same for `-p mbr-server-layers` with and without default features |
| `crates/mbr-spa/**` | same for `-p mbr-spa --all-features` |
| `apps/example-service/**` | `cargo test -p example-service` |
| any `llms.md` | `make llms-check` |
| batch end | `make check`, `make docker` |
