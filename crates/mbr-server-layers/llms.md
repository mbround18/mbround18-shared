## Purpose
Hardening middleware for axum in one fixed order. `Hardening::from_env()?.apply(router)` (or `::new()` with builder overrides) wraps the router in: body limit (413) → load shed + concurrency limit (503, `Retry-After: 2`) → optional per-IP rate limit (429) → timeout (408 by default) → request metrics (`mbr-metrics-text`) → `mbr-telemetry` trace spans → security headers (nosniff, `X-Frame-Options: DENY`, strict CSP, COOP, Referrer-Policy, Permissions-Policy, optional HSTS) → br/gzip compression → fresh `x-request-id` (inbound ignored) → CORS allow-list with credentials → same-origin gate for mutations (403 `cross_site_request` / `origin_not_allowed`, 415 `json_required`). Error responses are `mbr-errors` problem documents. Every knob reads from the environment through `mbr_config::Lookup`, so startup fails with exit 2 naming the variable (never the value) on a bad setting.

## When not to use
- Do not layer `tower_http::cors`, `DefaultBodyLimit` or `TimeoutLayer` yourself on top; the stack owns them and `apply` disables axum's default body limit in favour of `BODY_LIMIT_BYTES`.
- Do not use it for binding the port or shutting down; that is `mbr-server`.
- Do not expect `x-request-id`, spans or metrics on 413/503/429/408 responses; those layers sit outside the id/trace/metrics group (documented limitation).
- Do not call `apply` on a router you will still `.route()` on; add routes first, then `apply`, then `fallback_service` for the SPA.

## Features
- `rate-limit` (default): `RateLimitLayer`/`RateLimitConfig` (token bucket per `IpKey` or `HeaderKey`, LRU-bounded) and the `RATE_LIMIT_RPS` + `RATE_LIMIT_BURST` variables. Without it those variables are ignored and `Hardening::rate_limit` is absent.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `BODY_LIMIT_BYTES` | `4194304` | Request body cap; `0` = unlimited |
| `CONCURRENCY_LIMIT` | `1024` | In-flight requests before 503; must be ≥ 1 |
| `REQUEST_TIMEOUT_SECS` | `30` | Handler timeout; `0` = none |
| `REQUEST_TIMEOUT_STATUS` | `408` | `408`, `503` or `504` for a timed-out request |
| `HSTS` | `false` | `true` adds `Strict-Transport-Security: max-age=63072000; includeSubDomains` |
| `CSP` | strict policy | Replaces `Content-Security-Policy` (`default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'`) |
| `CORS_ALLOWED_ORIGINS` | unset | Comma-separated origins; `*` rejected (credentials are allowed) |
| `FRONTEND_URL` | unset | Fallback single origin when `CORS_ALLOWED_ORIGINS` is unset |
| `RATE_LIMIT_RPS`, `RATE_LIMIT_BURST` | unset | Per-IP token bucket (`f64` > 0, `u32` ≥ 1); both or neither |

## Wiring example
```rust
use std::sync::Arc;
use axum::{Router, routing::get};
use mbr_server_layers::{Hardening, SameOriginForMutations};

fn app(registry: &Arc<mbr_metrics_text::Registry>) -> Result<Router, mbr_config::StartError> {
    let router = Router::new().route("/api/hello", get(|| async { "hi" }));
    let hardened = Hardening::from_env()?                       // BODY_LIMIT_BYTES, CORS_*, ...
        .metrics(registry)?                                     // http_requests_total, ...
        .origin_policy(Some(Arc::new(SameOriginForMutations::default())))
        .apply(router);
    Ok(hardened)                                                // then mbr_server::serve(..)
}
```
Builder switches: `body_limit(None)`, `timeout(None)`, `trace(false)`, `security_headers(None)` or `Some(SecurityHeaders::default().csp(Csp::strict().script_src([..])))`, `compression(false)`, `request_id(None)`, `cors(None)`, `rate_limit(None)`. Handler-set headers are never overwritten.

## Test adapter
Drive `Hardening::new().apply(router)` with `mbr_testkit_http::oneshot` / `get_json`; use `Hardening::from_lookup(&HashMap::from([(BODY_LIMIT_BYTES.to_owned(), "1024".to_owned())]))` instead of the process environment. Determinism hooks: `RequestIdLayer::with_source(FakeRandom::from_seed(7))` for a fixed id, `RateLimitLayer::new(cfg).with_clock(Arc::new(FakeClock::epoch()))` for bucket refills, `#[tokio::test(start_paused = true)]` for timeouts and load shedding. `tests/env_docs.rs` keeps `docs/guides/server.md` in step with the variable names.
