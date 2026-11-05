# Contract: `Hardening` layer stack

## API
```rust
let router = Hardening::from_env()?.apply(router);                 // production
let router = Hardening::default().apply(router);                   // no env
let router = Hardening::default()
    .body_limit(16 << 20)
    .timeout_status(StatusCode::SERVICE_UNAVAILABLE)?
    .metrics(registry.clone())
    .cors(CorsConfig::new([Origin::from_str("https://app.example.com")?]))
    .origin_policy(Arc::new(SameOriginForMutations { require_json: false, exempt_paths: vec!["/webhooks".into()] }))
    .rate_limit(RateLimitConfig { rps: 20.0, burst: 40, max_keys: 10_000 })
    .apply(router);
```

## Order (outer → inner) — frozen; a change requires a spec amendment
1. BodyLimit — 2. HandleError[LoadShed → ConcurrencyLimit → (RateLimit) → Timeout] — 3. RequestMetrics — 4. Trace — 5. SecurityHeaders — 6. Compression — 7. RequestId — 8. (Cors) — 9. OriginGate — 10. Router.

`tests/ordering.rs` asserts this by injecting a probe handler that records the extension/header state and by checking each early-exit response for the headers the layers outside it add (a 503 from load-shed carries no `X-Content-Type-Options` because SecurityHeaders is inner to it; a 403 from the origin gate carries `x-request-id`, the security headers and a trace span).

## Environment (`Hardening::from_lookup`)
| Var | Type | Default | Error on bad value |
|---|---|---|---|
| `BODY_LIMIT_BYTES` | `usize`, `0` = disabled | 4194304 | `InvalidEnv` |
| `CONCURRENCY_LIMIT` | `usize` ≥ 1 | 1024 | `InvalidEnv` |
| `REQUEST_TIMEOUT_SECS` | `u64`, `0` = disabled | 30 | `InvalidEnv` |
| `REQUEST_TIMEOUT_STATUS` | `408` \| `503` \| `504` | 408 | `InvalidTimeoutStatus` |
| `CORS_ALLOWED_ORIGINS` | comma list of origins | unset = CORS off | `InvalidOrigin`, `WildcardWithCredentials` |
| `FRONTEND_URL` | single origin (used if `CORS_ALLOWED_ORIGINS` unset) | unset | `InvalidOrigin` |
| `HSTS` | bool | false | `InvalidEnv` |
| `CSP` | full header value | strict default | `InvalidCsp` (not a valid header value) |
| `RATE_LIMIT_RPS` + `RATE_LIMIT_BURST` | `f64` > 0, `u32` ≥ 1 (both or neither) | unset = off | `InvalidEnv` |

## Responses produced by the stack
| Layer | Condition | Status | Headers | Body |
|---|---|---|---|---|
| BodyLimit | `Content-Length` > limit | 413 | `content-type: application/problem+json` | `ApiError` code `payload_too_large` (no `requestId`: layer is outer) |
| BodyLimit | streamed body exceeds limit | 413 (axum rejection via `Limited`) | — | extractor rejection; with 003 `From<JsonRejection>` → `ApiError` |
| LoadShed | concurrency slots full | 503 | `Retry-After: 2`, problem content-type | code `overloaded` |
| RateLimit | bucket empty | 429 | `Retry-After: <ceil secs>` | code `rate_limited` |
| Timeout | handler exceeds timeout | 408 (or 503/504) | problem content-type | code `request_timeout` |
| RequestId | every response | — | `x-request-id: <32 hex>`; inbound value ignored | — |
| SecurityHeaders | every response, if not present | — | `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: strict-origin-when-cross-origin`, `Permissions-Policy: camera=(), microphone=(), geolocation=()`, `Content-Security-Policy: default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'`, `Cross-Origin-Opener-Policy: same-origin`, `Strict-Transport-Security: max-age=63072000; includeSubDomains` (only `HSTS=true`) | — |
| Compression | `Accept-Encoding` lists br/gzip, body ≥ 1024 bytes, content-type not `image/*`/`video/*`/already encoded | — | `Content-Encoding`, `Vary: Accept-Encoding` | compressed |
| Cors | preflight from allowed origin | 204 | `Access-Control-Allow-Origin: <origin>`, `-Allow-Credentials: true`, `-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS`, `-Allow-Headers: content-type, authorization, x-request-id`, `-Expose-Headers: x-request-id`, `-Max-Age: 600`, `Vary: Origin` | — |
| Cors | origin not in list | passes through without CORS headers (browser blocks) | — | — |
| OriginGate | mutation (POST/PUT/PATCH/DELETE) with `Sec-Fetch-Site: cross-site` | 403 | problem | code `cross_site_request` |
| OriginGate | mutation with `Origin` ≠ `Host` origin and ∉ allowed origins | 403 | problem | code `origin_not_allowed` |
| OriginGate | mutation, `require_json`, `Content-Type` not `application/json[; …]` | 415 | problem | code `json_required` |
| OriginGate | path has an `exempt_paths` prefix, or GET/HEAD/OPTIONS, or no `Origin`/`Sec-Fetch-Site` at all | pass | — | — |

`RequestMetrics` records `http_requests_total{method,status_class}` and `http_request_duration_seconds{method,status_class}` for every request except `/healthz`, `/readyz`, `/livez`, `/metrics`.

## Known limitation
Responses produced by layers 1-2 (413 on Content-Length, 503, 429, 408) carry no `x-request-id` header or `requestId` field, have no trace span and are not counted by the metrics layer, because those layers sit inside the error-handling group (FR-009 order). They are visible only in the `warn!` line emitted by the error handler (`target: "mbr_server_layers::overload"`, fields `status`, `path`, `method`). Accepted for the first version; revisit if operators need shed-request spans.

## Test obligations (`crates/mbr-server-layers/tests/`)
1. `hardening_default.rs`: every row of the responses table through `mbr_testkit_http::oneshot` on `Hardening::default().apply(router)`.
2. `ordering.rs`: order assertions described above; `apply` twice does not duplicate `x-request-id` (idempotent RequestId).
3. `request_id.rs`: `FakeRandom::from_seed(7)` yields a fixed 32-hex id; inbound `x-request-id: evil` is not echoed; `RequestId` extension available to handler and in `ApiError` body.
4. `cors_origin.rs`: env parsing (`CORS_ALLOWED_ORIGINS`, `FRONTEND_URL`, `*` rejected, bad origin rejected); preflight headers; origin gate table incl. `exempt_paths`.
5. `headers.rs`: all default headers present; handler-set `Content-Security-Policy` is not overwritten; `HSTS=true` adds HSTS; `Csp::strict().script_src(["'self'", "https://cdn"])` renders exactly.
6. `rate_limit.rs`: `FakeClock`; burst 3 rps 1 → 3 × 200 then 429 `Retry-After: 1`; advance 1 s → 200; LRU eviction at `max_keys`; `HeaderKey` and `IpKey` extraction.
7. `overload.rs`: concurrency 1 + blocked handler → second request 503 `Retry-After: 2`; timeout 50 ms (paused clock) → 408, `REQUEST_TIMEOUT_STATUS=504` → 504.
8. `body_limit.rs`: `Content-Length` over limit → 413 problem without reading body; chunked over limit → 413; `BODY_LIMIT_BYTES=0` disables.
