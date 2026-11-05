# Contract: HTTP trace layer (`mbr_telemetry::axum::trace_layer`)

Feature `axum`. Returns `tower_http::trace::TraceLayer` with mbr policies; applied with `Router::layer` (005's `Hardening` places it in the agreed position).

## Builder

```rust
let layer = mbr_telemetry::axum::trace_layer()
    .skip_paths(["/healthz", "/readyz", "/health/live", "/health/ready", "/metrics"]) // default; replaces
    .also_skip(["/internal/ping"])                                                     // extends
    .redact_query_keys(["code", "state", "token", "access_token"])                     // default
    .record_headers(["x-request-id"])                                                  // default none
    .trust_forwarded_headers(false)                                                    // default false
    .finish();
```

## Span

| Property | Value |
|---|---|
| Level | `INFO` |
| Target | `mbr_telemetry::http` |
| Name | `"{METHOD} {route}"` where `route` is `axum::extract::MatchedPath` (e.g. `GET /users/{id}`); `"{METHOD} unmatched"` when no route matched |
| Skipped paths | exact match on `uri.path()` against the skip set → `Span::none()`; no event is emitted either |

### Fields recorded on request (all declared up front)

| Field | Source | Notes |
|---|---|---|
| `otel.name` | same as span name | lets tracing-opentelemetry rename |
| `otel.kind` | `"server"` | |
| `http.request.method` | request method | upper-case |
| `http.route` | `MatchedPath` | omitted (stays `Empty`) when unmatched |
| `url.path` | `uri.path()` | raw path, no decoding |
| `url.query` | `uri.query()` | omitted when empty; values for keys in the redact set replaced by `[redacted]`; other pairs kept |
| `url.scheme` | from `uri.scheme()` or `x-forwarded-proto` when trusted | default `http` |
| `server.address` | `Host` header host part | |
| `user_agent.original` | `User-Agent` | omitted if absent |
| `client.address` | `ConnectInfo<SocketAddr>` ip; if `trust_forwarded_headers`, left-most `X-Forwarded-For` | omitted if neither |
| `network.protocol.version` | `1.0` \| `1.1` \| `2` \| `3` from `req.version()` | |
| `http.request.header.<name>` | for each `record_headers` entry present | `authorization`, `cookie`, `set-cookie`, `proxy-authorization` never recorded |
| `request_id` | `mbr_errors::RequestId` request extension if present | 003 defines the type, 005's layer inserts it; `Empty` otherwise |
| `http.response.status_code` | `Empty` | recorded on response |
| `otel.status_code` | `Empty` | recorded on response |
| `latency_ms` | `Empty` | recorded on response |

### On response
- `http.response.status_code = status.as_u16()`
- `latency_ms = latency.as_secs_f64() * 1000.0` (f64)
- 5xx → `otel.status_code = "ERROR"` and one `error!` event `"request failed"` with `status`; 4xx → nothing extra; otherwise `otel.status_code` stays unset (OTel `Unset`).
- One `info!` event `"request completed"` with `status` and `latency_ms` (so fmt-only deployments get an access log line). Disabled with `.access_log(false)`.

### On failure (classifier `ServerErrorsAsFailures`)
- `MbrOnFailure` records `otel.status_code = "ERROR"` and `error.type = <classification>` for transport-level failures (connection reset mid-body); status failures are already handled on response so no duplicate event is emitted.

## Parent extraction
With `otlp-http` or `otlp-grpc` compiled: `MakeSpan` calls `OpenTelemetrySpanExt::set_parent(extract(headers))` where `extract` uses the global propagator (TraceContext + Baggage). Without an OTel layer installed this is a no-op (research R8). Invalid `traceparent` → fresh root span, no warning (per W3C).

## Not exporting
When `is_exporting() == false` the layer behaves identically except that no OTel span is created by tracing-opentelemetry (the layer is absent). The fixed field list is still recorded for the fmt output.

## Wire-visible behaviour
The layer never modifies the request or response. It does not add `traceparent` to responses (`traceresponse` is out of scope).

## Test obligations (tests/trace_layer.rs, via `mbr-testkit-http`)
1. `GET /users/42` on route `/users/{id}` → one finished span named `GET /users/{id}` with `http.route`, `url.path=/users/42`, `http.response.status_code=200`.
2. `GET /healthz` → zero spans.
3. `GET /cb?code=abc&foo=1` → `url.query = "code=[redacted]&foo=1"`.
4. Incoming `traceparent: 00-<trace>-<span>-01` → exported span's `trace_id` equals `<trace>`, parent span id equals `<span>`.
5. `GET /nope` (no route) → span `GET unmatched`, status 404, no `otel.status_code`.
6. Handler returning 500 → `otel.status_code=ERROR` and one `error!` event captured by `capture_logs()`.
