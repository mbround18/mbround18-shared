# Feature Specification: HTTP Server, Hardening Layers and SPA Serving

**Feature Branch**: `005-server`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-server (ServiceSpec, serve, shutdown_signal, spawn, TLS listener, crypto provider), mbr-server-layers (Hardening tower stack, rate limit), mbr-spa (StaticSite for Vite dist); example-service becomes the reference wiring"

**Research**: `docs/research/03-server-observability-patterns.md` §1–2, §9, "Recommended split"

## Context

Eleven sibling repos each bootstrap an axum server by hand. The `shutdown_signal()` function is duplicated verbatim six times and in five variants; two of them (bopomofo, offroad) only wait on Ctrl-C, so a Kubernetes SIGTERM is ignored and the pod is killed at the grace deadline mid-request. Two more (audit-mcp, comp-rizzr) call `axum::serve` with no graceful shutdown at all. The best accept loop lives in fathom keel `serve.rs::serve_until` (hyper-util, `GracefulShutdown`, header read timeout, `ConnectInfo`, EMFILE backoff) and the cleanest library signature in valheim-muninn's `*-http` crates (`serve(listener, state, shutdown: impl Future)`); the only hardened TLS listener is finops `listener.rs`. The tower middleware stack is rebuilt per repo with drift in order and defaults (body limit 4 MiB / 16 KiB / 8 KiB, timeout status 408 / 503 / 504, concurrency 64 / 128 / 256); the request-id layer exists only in finops, CORS only in viki. SPA serving is reimplemented nine times, and only finops `site.rs` gets the API-prefix-404, 405 and extensionless-path rules right. This feature lifts each of those into three crates so a service is `serve(listener, Hardening::from_env().apply(router), shutdown_signal())` and a frontend is one `StaticSite` fallback.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service author boots a graceful axum server in five lines (Priority: P1)

A service author declares a `ServiceSpec`, binds a listener from `ListenArgs` (002), passes a router and `shutdown_signal()` to `serve`, and gets a production-grade accept loop: graceful drain on SIGTERM and SIGINT, header read timeout, peer address available via `ConnectInfo`, back-off instead of a busy loop when the process hits its file-descriptor limit, and telemetry flushed after the last connection closes.

**Why this priority**: Every HTTP service in every sibling repo needs this and two of them currently have a shutdown bug. Nothing else in this feature is usable without it.

**Independent Test**: `apps/example-service` starts, answers `/healthz`, receives SIGTERM while a slow request is in flight, completes that request, refuses new connections, exits 0 within the drain timeout, and its final span is exported.

**Acceptance Scenarios**:

1. **Given** a running server with one in-flight request, **When** SIGTERM arrives, **Then** the in-flight request completes with its normal status, new connections are refused, and the process exits 0 before the drain timeout.
2. **Given** a running server, **When** SIGINT (Ctrl-C) arrives, **Then** the behaviour is identical to SIGTERM.
3. **Given** a client that opens a TCP connection and sends no bytes, **When** the header read timeout elapses, **Then** the connection is closed without consuming a worker indefinitely.
4. **Given** `accept()` fails with EMFILE, **When** the loop retries, **Then** it sleeps with exponential back-off (capped) and logs once at `warn`, rather than spinning.
5. **Given** drain exceeds the configured drain timeout, **When** the timeout fires, **Then** remaining connections are aborted and the exit code is still 0 with a `warn` log naming the count.

---

### User Story 2 - Service author applies the hardened middleware stack in one call (Priority: P1)

A service author wraps their router with `Hardening::from_env().apply(router)` and gets the agreed layer order with sane defaults; each layer can be disabled or tuned through the builder or env, and the stack composes with `mbr-telemetry`'s trace layer and `mbr-errors` problem bodies without further glue.

**Why this priority**: The stack is where the drift between repos is largest and where a wrong order (e.g. timeout outside load-shed) silently changes semantics. It is independently valuable even for services that bring their own accept loop.

**Independent Test**: A `tower::ServiceExt::oneshot` test suite drives a router through the default stack and asserts each layer's observable behaviour (413, 503+Retry-After, 408, request-id echo, security headers, br compression, CORS preflight) with no network.

**Acceptance Scenarios**:

1. **Given** the default stack, **When** a request body exceeds the body limit, **Then** the response is 413 with an `mbr-errors` problem body, before the handler runs.
2. **Given** `concurrency = 2` and three simultaneous requests, **When** the third arrives, **Then** it receives 503 with `Retry-After: 2` without queueing.
3. **Given** a handler that sleeps past the timeout, **When** the timeout fires, **Then** the response status is the configured one (default 408) and the span records it.
4. **Given** a request carrying `x-request-id: evil`, **When** it passes the request-id layer, **Then** the client value is discarded, a fresh 32-hex id is set in request extensions and echoed in the response header.
5. **Given** a `video/mp4` response, **When** compression is enabled with the default exclusion predicate, **Then** the body is not compressed; a `text/html` response is br-compressed when the client accepts it.
6. **Given** `CORS_ALLOWED_ORIGINS` set, **When** a preflight from a listed origin arrives, **Then** it is answered with credentials allowed; an unlisted origin gets no CORS headers.

---

### User Story 3 - Frontend author serves a Vite `dist` correctly behind the API (Priority: P2)

A frontend author mounts `StaticSite::new(&static_dir_args)?` as the router fallback. API paths that miss return a JSON 404 rather than the SPA shell, client-side routes get `index.html`, hashed assets are cached forever, pages are never cached, and pre-compressed `.br` files are served when present.

**Why this priority**: Nine repos do this and most of them leak `index.html` to `/api/*` misses, which breaks API clients and masks routing bugs. Independent of US1/US2.

**Independent Test**: A `oneshot` suite against a temp `dist` fixture (index.html, 404.html, about.html, assets/app-abc123.js, assets/app-abc123.js.br) asserts every rule in FR-020 to FR-026.

**Acceptance Scenarios**:

1. **Given** the site is mounted with API prefixes `["/api", "/graphql", "/auth"]`, **When** `GET /api/missing` arrives, **Then** the response is 404 `application/problem+json`, never `index.html`.
2. **Given** `GET /settings/profile` (extensionless, not an API prefix), **When** no file matches, **Then** `index.html` is served with `Cache-Control: no-cache`.
3. **Given** `GET /about`, **When** `about.html` exists in `dist`, **Then** it is served (prerendered route) before falling back to `404.html` then `index.html`.
4. **Given** `GET /assets/app-abc123.js` with `Accept-Encoding: br`, **When** `app-abc123.js.br` exists, **Then** it is served with `Content-Encoding: br` and `Cache-Control: public, max-age=31536000, immutable`.
5. **Given** `POST /some/page`, **When** it reaches the site fallback, **Then** the response is 405 with `Allow: GET, HEAD`.
6. **Given** `STATIC_DIR` points at a directory without `index.html`, **When** the service starts, **Then** startup fails with a config error naming the path (exit code per 002).

---

### User Story 4 - Operator terminates TLS in-process with a hardened listener (Priority: P2)

An operator deploying outside Kubernetes (or behind a PROXY-protocol load balancer) enables the `tls` feature, supplies cert/key paths from `TlsArgs`, and gets TLS 1.3-only with ALPN h2 + http/1.1, a bounded handshake concurrency, a handshake timeout, optional PROXY protocol v2 parsing for the real client address, and a companion plain-HTTP listener that redirects to HTTPS.

**Why this priority**: Only finops needs this today, but it is the hardest part to get right and the most dangerous to copy by hand. Feature-gated so the default build pays nothing.

**Independent Test**: An integration test binds `127.0.0.1:0` with a self-signed cert, confirms a TLS 1.2 client is rejected, an h2 client negotiates, more than 1024 concurrent handshakes queue rather than fail, and a slow handshake is dropped at 10 s (injected clock).

**Acceptance Scenarios**:

1. **Given** the `tls` feature and valid cert/key, **When** a client offers only TLS 1.2, **Then** the handshake is refused.
2. **Given** a PROXY v2 header from a trusted source, **When** parsed, **Then** `ConnectInfo` carries the original client address; from an untrusted source the connection is dropped.
3. **Given** the redirect listener on port 80, **When** `GET http://host/path?q=1` arrives, **Then** the response is 308 to `https://host/path?q=1` with no body.

---

### User Story 5 - Test author spins up a real-port server in a test (Priority: P3)

A test author calls `spawn(router).await?` and receives a `ServerHandle` with the bound `SocketAddr` and a `shutdown()` method, so integration tests (OIDC callbacks, WebSocket clients, `reqwest` flows) run against a real socket on `127.0.0.1:0` and tear down deterministically.

**Why this priority**: Lifted from nats-map `app.rs::spawn`; small, and 003's `mbr-testkit-http` points at it for anything `oneshot` cannot cover.

**Independent Test**: Two tests spawn servers concurrently, each gets a distinct port, both shut down within the test without leaking tasks (verified with a tokio runtime that asserts no pending tasks).

**Acceptance Scenarios**:

1. **Given** `spawn(router)`, **When** awaited, **Then** the handle exposes `addr()` on an ephemeral port and `url(path)` helper.
2. **Given** a handle, **When** `shutdown().await` is called, **Then** the accept loop stops and the method returns only after the server task has finished.
3. **Given** a handle dropped without `shutdown()`, **When** the test ends, **Then** the server task is aborted (no orphaned listener).

---

### Edge Cases

- Non-Unix target: `shutdown_signal()` only listens for Ctrl-C and the SIGTERM branch is `std::future::pending()`, matching the slam canonical body.
- `serve` is called twice with the same shutdown future: the second call is a compile error (the future is consumed), not a runtime surprise.
- The drain timeout is zero: in-flight connections are aborted immediately after the signal; still exit 0.
- Hardening is applied twice (nested): request-id is idempotent (keeps the id already in extensions); other layers double up and a `debug_assert!` plus a `warn` log flags the nesting.
- `StaticSite` path traversal (`/../Cargo.toml`, percent-encoded variants): `tower-http::ServeDir` rejection is preserved and the result is 404, never a file outside `dist`.
- `dist` contains `index.html.br` but the client does not accept br: the uncompressed file is served.
- `install_crypto_provider()` is called twice (e.g. by `mbr-server` and an OIDC client): the second call is a no-op, never a panic.
- Trace layer requested but `mbr-telemetry` is not initialised: the layer is a pass-through; no spans, no panic.
- `CORS_ALLOWED_ORIGINS` is set to `*` with credentials: rejected at startup as a config error (browsers refuse the combination anyway).

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-server` MUST export `ServiceSpec { name: &'static str, title: &'static str, default_port: u16 }` used for the telemetry service name, the startup banner, and the `ListenArgs` port default (002).
- **FR-002**: `mbr-server` MUST export `serve(listener: TcpListener, router: Router, shutdown: impl Future<Output = ()>) -> Result<()>` implementing a hyper-util `auto` accept loop with `GracefulShutdown`, a header read timeout (default 10 s), `ConnectInfo<SocketAddr>` on every connection, and EMFILE/ENFILE back-off (10 ms doubling to 1 s), following fathom keel `serve_until`. A `ServeOptions` builder MUST expose header timeout and drain timeout (default 30 s, env `SHUTDOWN_DRAIN_TIMEOUT`).
- **FR-003**: `mbr-server` MUST export `shutdown_signal() -> impl Future<Output = ()>` that resolves on either Ctrl-C or SIGTERM on Unix (`tokio::select!`), and on Ctrl-C only elsewhere. It MUST log the signal name at `info` once.
- **FR-004**: `mbr-server` MUST export `spawn(router) -> Result<ServerHandle>` binding `127.0.0.1:0`, with `ServerHandle::{addr, url, shutdown}`, a oneshot-triggered graceful stop, and abort-on-drop, following nats-map `spawn()`.
- **FR-005**: `mbr-server` MUST export `install_crypto_provider()` that installs the `ring` rustls provider idempotently and MUST be called by `serve` and `spawn`.
- **FR-006**: `serve` MUST wire `mbr-health` (003) automatically when given a `HealthRoutes` (default `/healthz`, `/readyz`) and MUST, after the accept loop returns, flip readiness to failing, await the drain, then call the `mbr-telemetry` (004) guard flush so the shutdown span is exported. Health and telemetry are optional dependencies behind `health` and `telemetry` features, both on by default.
- **FR-007**: Behind the `tls` feature, `mbr-server::tls` MUST provide `TlsListener::bind(addr, TlsArgs)` with: TLS 1.3 only, ALPN `h2` then `http/1.1`, a `Semaphore(1024)` bounding concurrent handshakes, a 10 s handshake timeout, optional PROXY protocol v2 parsing gated by a trusted-CIDR list, and `RedirectListener::bind(addr)` answering every request with 308 to the HTTPS origin, per finops `listener.rs`. Certificate reload is out of scope.
- **FR-008**: `mbr-server` MUST NOT depend on `openssl`/`native-tls`; the deny gate from 001 applies.
- **FR-009**: `mbr-server-layers` MUST export `Hardening` with `from_env()`, per-layer setters, `disable_<layer>()` for every layer, and `apply(Router) -> Router`, producing exactly this outer-to-inner order (mimir `router()` + finops `harden`): body limit → load-shed + concurrency limit → timeout → metrics → trace → security headers → compression → request-id → CORS → origin/CSRF gate.
- **FR-010**: Body limit MUST default to 4 MiB (`BODY_LIMIT_BYTES`), check `Content-Length` before reading, and return 413 as an `mbr-errors` problem body.
- **FR-011**: Load-shed + concurrency MUST default to 128 in-flight (`MAX_IN_FLIGHT`) and return 503 with `Retry-After: 2` via `HandleErrorLayer` (mimir).
- **FR-012**: Timeout MUST default to 30 s (`REQUEST_TIMEOUT_SECS`) with the status configurable; default 408, with 503 and 504 accepted. Decision: 408 is the default because it is what the majority of sibling services already return and clients treat it as retryable; 503/504 remain selectable for callers that want load-balancer semantics.
- **FR-013**: Metrics and trace layers MUST be re-exported from `mbr-telemetry` (004) rather than reimplemented; `/healthz` and `/readyz` MUST be excluded from spans and request metrics.
- **FR-014**: Security headers MUST set `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: strict-origin-when-cross-origin`, `Permissions-Policy` (camera, microphone, geolocation off), `Strict-Transport-Security` when `HSTS=true`, and a `Content-Security-Policy` from a `Csp` builder with the mimir default (`default-src 'self'`, no inline scripts); every header individually overridable.
- **FR-015**: Compression MUST enable br and gzip with a `NotForContentType` predicate defaulting to `video/`, `audio/`, `image/` and `application/octet-stream`, extendable by the caller (offroad).
- **FR-016**: Request-id MUST generate a 32-hex lowercase id from `RandomSource` (injectable, 003 testkit), discard any client-supplied `x-request-id`, store `RequestId` in request extensions, echo it in the response header, and make it available for `mbr-errors` bodies and GraphQL `extensions.requestId` (010), per finops `layers/request_id.rs`.
- **FR-017**: CORS MUST be configured from `CORS_ALLOWED_ORIGINS` (comma list) with `FRONTEND_URL` as fallback, credentials allowed for listed origins, `Vary: Origin`, and be disabled when neither variable is set (viki).
- **FR-018**: The origin/CSRF gate MUST be a hook `OriginPolicy` trait with a default `SameOriginForMutations` implementation (reject non-GET/HEAD/OPTIONS whose `Origin`/`Sec-Fetch-Site` is cross-site, require JSON content type), lifted from bopomofo `same_origin_json` and finops `layers/origin.rs`; apps MAY provide their own.
- **FR-019**: `mbr-server-layers::rate_limit` MUST provide a token-bucket `RateLimitLayer` keyed by a caller-supplied `KeyExtractor` (default: `ConnectInfo` IP), with `Clock` injected (003), configurable capacity and refill, 429 with `Retry-After`, and bounded key cardinality (LRU eviction), per finops.
- **FR-020**: `mbr-spa` MUST export `StaticSite::new(args: &StaticDirArgs) -> Result<StaticSite>` (002 arg group: `--static-dir`/`STATIC_DIR`, default `./dist`) that fails at construction when `index.html` is missing, and `StaticSite::into_service()` suitable for `Router::fallback_service`.
- **FR-021**: `StaticSite` MUST accept `api_prefixes` (default `["/api", "/graphql", "/auth", "/healthz", "/readyz", "/metrics"]`); misses under them MUST return 404 `application/problem+json` via `mbr-errors` and never `index.html`.
- **FR-022**: Non-GET/HEAD methods reaching `StaticSite` MUST return 405 with `Allow: GET, HEAD`.
- **FR-023**: For a path with no file match, the fallback chain MUST be `<path>.html` → `404.html` (status 404) → `index.html` (status 200), applied only to extensionless paths; paths with an extension that miss return 404 (valheim.boop.ninja + finops `site.rs`).
- **FR-024**: Responses under `/assets/` MUST carry `Cache-Control: public, max-age=31536000, immutable`; all HTML responses MUST carry `Cache-Control: no-cache`.
- **FR-025**: `StaticSite` MUST serve precompressed `.br` (and `.gz`) siblings when the client accepts them (`ServeDir::precompressed_br/gzip`).
- **FR-026**: `StaticSite` MUST reject path traversal and hidden-file access (`/.env`) with 404.
- **FR-027**: `apps/example-service` MUST be rewritten to: parse 002 args, init 004 telemetry, build a router with `mbr-health` and one JSON route, apply `Hardening::from_env()`, mount `StaticSite` when `STATIC_DIR` is set, and call `serve(listener, router, shutdown_signal())`. Its `main.rs` MUST be under 60 lines and is the snippet copied into `llms.md`.
- **FR-028**: All three crates MUST ship `llms.md` (001 FR-010), compile their README wiring example as a doctest, use `#![forbid(unsafe_code)]`, and expose `thiserror` `#[non_exhaustive]` error enums (`ServeError`, `TlsError`, `SiteError`).

### Key Entities

- **ServiceSpec**: static identity of a service (name, title, default port); input to telemetry resource, banner and listen defaults.
- **ServerHandle**: a running test server — bound address, URL helper, graceful shutdown trigger; aborts on drop.
- **Hardening**: ordered, toggleable description of the tower stack; `apply` is the only way to materialise it so order cannot drift.
- **RequestId**: 32-hex server-generated identifier living in request extensions; the join key between logs, problem bodies and GraphQL extensions.
- **StaticSite**: a validated `dist` root plus API prefixes and cache policy; a `tower::Service` used as the router fallback.
- **OriginPolicy**: hook deciding whether a mutating request is allowed based on origin headers.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Migrating bopomofo or offroad to `mbr-server` removes their hand-written shutdown and accept code and fixes the ignored-SIGTERM bug with a diff that only deletes lines in their `main.rs` besides the dependency line.
- **SC-002**: `apps/example-service` under `kill -TERM` with an in-flight 2 s request exits 0 in under 3 s with the request completed, verified in CI.
- **SC-003**: The default `Hardening` stack adds under 50 µs p50 latency per request on the example service in a local `oha` run compared with the bare router.
- **SC-004**: 100% of the `StaticSite` rules (FR-020 to FR-026) are covered by deterministic `oneshot` tests against a fixture directory; no test opens a port.
- **SC-005**: The `tls` feature compiles out entirely: `cargo tree` for a default build shows no `rustls`/`tokio-rustls` beyond what `mbr-telemetry` already pulls.
- **SC-006**: The canonical wiring in `llms.md` compiles as a doctest and is the same text as `apps/example-service/src/main.rs` minus argument parsing.

## Assumptions

- 002 provides `ListenArgs` (`--port`/`PORT`, `--bind`), `StaticDirArgs` and `TlsArgs` clap arg groups and the exit-code convention; this spec consumes them and adds no CLI parsing of its own.
- 003 provides `mbr-errors` problem+json bodies, `mbr-health` probes/routes, and `mbr-testkit-http` (`oneshot` helpers, `Clock`, `RandomSource`); 004 provides the trace/metrics layers and the telemetry `Guard`.
- hyper 1.x, hyper-util, tower 0.5 and tower-http are the HTTP substrate; `axum::serve` is not used because it lacks the header timeout and EMFILE handling.
- The in-memory adapter for this feature is `spawn()` plus `oneshot`: there is no vendor to abstract, so the constitution's adapter rule is satisfied by the TLS listener being a feature, not a default.
- Certificate hot-reload, HTTP/3 and `tower_governor` integration are out of scope; the token-bucket layer covers today's uses.
- Prerendered HTML discovery is file-system based at request time (stat), not an index built at startup; `dist` is small enough that this is fine.
