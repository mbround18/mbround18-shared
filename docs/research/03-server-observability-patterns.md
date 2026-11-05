# HTTP server bootstrap, config, observability, errors, GraphQL, testing patterns

Extracted 2026-11-05. Source material for server/telemetry/config/errors/health/graphql specs.

**Headline:** slam-usa already has the shared crates (`libs/service`, `libs/telemetry`, `libs/config`, `libs/testkit`) — lift that skeleton. valheim-muninn `telemetry-core` is already consumed by valheim.boop.ninja via git dep.

## 1. Bootstrap
| Repo | Entry | Shutdown |
|---|---|---|
| slam-usa | `libs/service`: `ServiceSpec{name,title,default_port}` → `init(&spec)->Settings` → `serve(&spec,&settings,router)` | `shutdown_signal()` Ctrl-C + SIGTERM, flush telemetry after |
| nats-map | `app.rs:95 run()`, `:146 spawn()->ServerHandle{addr, shutdown oneshot}` for tests; `AppState` ~17 fields w/ builders | Ctrl-C+SIGTERM, stops poller after |
| finops | `main.rs:286 serve()` tokio::select over listener/redirector/sweeper/jobs; `ApiDeps` Arc-dyn ports + `ApiConfig` | SIGTERM/SIGINT array |
| fathom keel | `serve.rs:381 serve_until(listener, app, shutdown)` hyper-util accept loop, GracefulShutdown, header_read_timeout, ConnectInfo, EMFILE backoff | |
| bopomofo | generic `AppState<S,P>` manual Clone | **Ctrl-C only** |
| viki | 909-line main.rs | |
| offroad | inline | **Ctrl-C only** |
| valheim-muninn | each `*-http` exposes `serve(listener, state, shutdown: impl Future)` — cleanest library shape | caller-supplied |
| k8s-reaper | `reaper-observability/src/http.rs:235 serve(addr, router, shutdown)` | |
| audit-mcp, comp-rizzr | `axum::serve` **no graceful shutdown** | |
- TLS: no axum-server. finops `listener.rs` (TLS1.3-only ring, ALPN h2+http/1.1, hyper-util auto accept loop, Semaphore(1024), 10s handshake/header timeout, PROXY v2 parsing, plain-HTTP redirect listener); fathom keel `tls.rs`. `install_crypto_provider()` ring default (fathom startup.rs, slam export.rs).
- `shutdown_signal` duplicated verbatim ~6× + variants ×5. Canonical slam body: ctrl_c + unix SIGTERM select, pending on non-unix.
- Refs: structure slam ServiceSpec/init/serve; API shape valheim serve(listener,state,shutdown); test harness nats-map spawn()->ServerHandle; hardened listener finops.

## 2. tower / tower-http layers
- TraceLayer: nats-map, bopomofo (path-only span to hide OAuth codes), slam `libs/service/src/trace.rs` (best: otel.name "{METHOD} {route}" from MatchedPath, http.route, status on response, traceparent extract, fixed field list, no spans for /healthz /readyz, only when exporting), viki, gh-audit, offroad, valheim.
- Compression: nats-map br+gzip; offroad `NotForContentType("video/")`.
- Timeout: `TimeoutLayer::with_status_code` 408 (fathom, viki), 504 offroad, 503 valheim; finops hand-rolled problem+json 408.
- CORS: viki only (origin list env, FRONTEND_URL fallback, credentials).
- Request ID: finops `layers/request_id.rs` (32-hex, discards client x-request-id, ext + echo + GraphQL extensions.requestId). slam records gateway x-slam-request.
- Body limits: DefaultBodyLimit (fathom, viki 4MiB, audit-mcp); RequestBodyLimitLayer (mimir 16KiB, gh-audit 8KiB); finops hand-rolled w/ Content-Length precheck + Limited + separate upload limit.
- Concurrency/load-shed: ConcurrencyLimitLayer offroad 64, valheim 256; mimir `HandleErrorLayer(overloaded)+load_shed().concurrency_limit(128)` 503 Retry-After:2.
- Rate limit: tower_governor viki /mcp (keyed by identity); hand-rolled finops token bucket w/ injected clock, gh-audit, fathom depths, slam upload-edge.
- Security headers/CSP: mimir `SECURITY_HEADERS` + SetResponseHeaderLayer; valheim.boop.ninja; finops `layers/headers.rs`; gh-audit.
- Origin/CSRF: bopomofo `same_origin_json`, mimir `mutation_allowed`, finops `layers/origin.rs`, fathom CsrfLayer.
- Static/SPA ×9: nats-map `ServeDir.precompressed_br().fallback(ServeFile index.html)` as fallback_service after API routes; fathom `/assets` nest + explicit `/api/*` `/auth/*` not_found; **finops `site.rs::serve` most correct** (problem+json 404 for /api*, 405 non-GET/HEAD, index.html only for extensionless paths); valheim.boop.ninja prerendered foo.html→404.html→index; mimir immutable /assets, no-cache pages. `--static-dir`/`STATIC_DIR` flag: nats-map default ./dist, finops startup check index.html exists, bopomofo Option.
- Layer ordering ref: finops `layers/mod.rs::harden`; best stack mimir `router()`: body limit → load-shed+concurrency → timeout → metrics → trace → security headers.

## 3. Config
- nats-map figment: `Toml::file` + `Env::prefixed("NATSMAP_").split("__")` + clap overlay + normalize + validate; precedence CLI>env>TOML>Default; `deny_unknown_fields`; `ConfigError{Parse,Invalid}`; credential types don't impl Serialize; `check-config` subcommand exit 1/2.
- clap derive `env =` everywhere else (finops `hide_env_values`, `requires = "tls_key"`, `*_FILE` args, `StartError` w/ exit codes; bopomofo; offroad; keel; k8s-reaper).
- viki dotenvy + `env_var` NAME/NAME_FILE/NAME_BASE64. slam `Settings::from_env`. fathom `HostedConfig::from_env` exit codes 2=config, 3=OIDC discovery.

## 4. Observability (9 init implementations)
| Impl | Transport | Signals | Notes |
|---|---|---|---|
| slam `libs/telemetry` | HTTP proto | traces+metrics+logs (LogBridge) | never fails init; Drop uses block_in_place, refuses on current-thread; sampler OTEL_TRACES_SAMPLER; OTEL_RESOURCE_ATTRIBUTES parsed/testable `from_lookup`; W3C propagator; filters exporter noise |
| nats-map `natsmap-telemetry` | gRPC | traces+metrics | TelemetryError; AtomicBool double-init guard |
| finops `finops-telemetry` | gRPC | traces+metrics+logs | endpoint private-network only; typed SpanName/Attr/Counter + redact.rs |
| fathom keel/depths `telemetry.rs` ×2 | HTTP | traces+metrics | JSON stderr, KEEL_LOG; service.version from build env; near-copies 256/343 lines |
| k8s-reaper `reaper-observability` | HTTP | per-signal env gates | LogFormat Json/Text; InitError |
| viki | gRPC | traces | expect panics; **shutdown() no-op, spans never flushed** |
| bopomofo ×4 apps | HTTP | traces | byte-identical except tracer name |
| offroad/gh-audit/meili | none | fmt only | |
| audit-mcp | none | own JSON-line stderr logger | stdout reserved for MCP |
- `Guard`+`Drop`+shutdown-providers pattern ×7.
- Metrics: prometheus_client OpenMetrics (k8s-reaper); prometheus crate (audit-mcp, meili actix); valheim `telemetry-core` bounded label sets, no-I/O registry, Prometheus text (used cross-repo); offroad hand Counters + tracing Layer counting warn/error + `/otel/v1/logs` receiver.

## 5. Health
| Repo | Paths | Checks | Shape |
|---|---|---|---|
| slam | /healthz /readyz `health_router_with(check)` | closure; healthz never checks | text ok / 503 |
| nats-map | same | watch<bool> | text |
| fathom keel | same | select 1 | `{"ok":true}` / 503 `{"error":"database_unavailable"}` |
| k8s-reaper | + /metrics | atomics: caches synced, config applied, last cycle within 3·interval; liveness window | 200 ok / 503 one-line reason |
| viki | /health/live /health/ready /health/schema | DB hard, Redis degraded, pool stats, 5s timeout | JSON {status,checks,timestamp}; schema hash |
| finops/bopomofo/offroad/gh-audit | /healthz | none | |

## 6. Errors
- Bodies: (1) `{"error": msg}` slam `ApiError{status,message}` w/ `internal(cause)` logs+hides; fathom `error(StatusCode,&str)` duplicated; offroad `ApiError(StatusCode,String)` From impls. (2) RFC 7807 problem+json finops `problem.rs` `{type,title,status,code}` used by all layers. (3) plain `(StatusCode,&str)` nats-map/bopomofo/mimir.
- thiserror for config/startup/telemetry; anyhow at binary edge (nats-map, bopomofo, viki, audit-mcp); finops/fathom map to ExitCode; miette only nats-map policy loader.
- GraphQL: bopomofo `extend_with code`; finops rewrites unclassified to INTERNAL + requestId.

## 7. GraphQL (async-graphql)
| Repo | Build | Context | Auth | Subs | SDL |
|---|---|---|---|---|---|
| nats-map | ~11 .data() | per-request RequestCache + CurrentPrincipal from Extension | Cedar in resolvers | GraphQLWebSocket ALL_WEBSOCKET_PROTOCOLS | `export-schema` subcommand |
| finops | limit_depth 12, complexity 1000, disable_introspection in prod | layers → request.data(scope); exec in spawn | layers | none | schema-first `packages/contract/schema.graphql`; build.rs SHA-256 sdl_hash |
| bopomofo | 2 .data() | Auth{SignedOut,Allowed,NotAllowed} from cookie | | none | `server schema` subcommand |
| viki | depth/complexity env 12/1200, MergedObject, merged SubscriptionRoot | JWT claims → req.data | WS on_connection_init payload | /graphql/ws | EXPORT_SCHEMA_PATH, /health/schema |
| mimir | depth 6, complexity 200 | encrypted cookie visitor | Origin+JSON mutation gate | /graphql/ws | contract test vs `schema.graphql`, `MIMIR_SCHEMA_BLESS=1` |

## 8. gRPC: valheim husk-grpc only server (Gate per-method, not interceptor); fathom tonic client; viki metadata propagation helpers. Not enough for a crate; put traceparent injection in telemetry.

## 9. Testing
- `tower::ServiceExt::oneshot` dominant (slam 74 files, finops 25). No axum-test/rstest.
- slam `libs/testkit::http` send_json/get_json/get_bytes — lift as is.
- Real-port: nats-map spawn()->ServerHandle; fathom serve_until; bind 127.0.0.1:0.
- wiremock: nats-map OIDC; fathom 15 files. insta: bopomofo, k8s-reaper, finops (domain snapshots).
- Injectable env lookups (slam from_lookup, fathom, k8s-reaper); injectable Clock/RandomSource.

## 10. Runtime flags
- nats-map `flags.rs`: `Flags` struct in `FlagStore` ArcSwap, hot-reload on file change (`watch` feature), `FlagsSource` abstraction, injected into GraphQL data. finops `RuntimeFlags::from_environment` + per-household sealed overrides. bopomofo flags in Mongo + CLI. None in slam/viki/offroad/fathom.

## Recommended split (agent)
server-core (ServiceSpec, serve(listener,router,shutdown), shutdown_signal, spawn()->ServerHandle, tls feature finops listener, install_crypto_provider, https redirect) · server-layers Hardening builder (trace, request-id, body limit, timeout, load-shed+concurrency, token-bucket/governor, CORS env, security headers, compression predicate, origin/CSRF) · spa StaticSite (finops logic + immutable assets + br + prerendered + startup check + clap StaticDirArgs) · telemetry (slam base; HTTP|gRPC; OtelConfig::from_lookup; service.version; LogFormat; noise filter; safe Guard Drop; panic hook) + metrics-text (valheim telemetry-core + /metrics handler) · config (figment loader + env_var _FILE/_BASE64 + clap arg groups ListenArgs/StaticDirArgs/OtelArgs/DbArgs + exit-code convention) · errors (ApiError{status,code,message}, log-and-hide internal, {"error"}|problem+json, graphql ErrorExtensions) · health (Probe trait, hard/soft, timeouts, /healthz /readyz + aliases, text|JSON, 503 reason) · graphql-axum (schema hardening, POST/WS handlers w/ RequestContext hook, WS init auth, GraphiQL toggle, export-schema subcommand, bless contract test, sdl hash build.rs) · testkit-http · flags.
Migrate first: bopomofo, fathom keel/depths, viki, offroad.
