# Serving HTTP

Every mbround18 service binds its port the same way: an axum `Router`, wrapped by the
`mbr-server-layers` hardening stack, served by `mbr-server` with graceful shutdown, Kubernetes
probes and an optional `mbr-spa` frontend. This guide is for operators and for anyone wiring a
new service; crate APIs are in [`crates/mbr-server/llms.md`](../../crates/mbr-server/llms.md),
[`crates/mbr-server-layers/llms.md`](../../crates/mbr-server-layers/llms.md) and
[`crates/mbr-spa/llms.md`](../../crates/mbr-spa/llms.md). `apps/example-service` is the
reference wiring.

## Environment

All variables are optional. Numbers are plain integers (no units) unless noted.

| Variable | Default | Read by | Meaning |
|---|---|---|---|
| `HOST` | `0.0.0.0` | `mbr-config` `ListenArgs` | Bind address (`--host`). |
| `PORT` | `8080` | `mbr-config` `ListenArgs` | Listen port (`--port`). |
| `STATIC_DIR` | `./dist` | `mbr-config` `StaticDirArgs` | SPA directory (`--static-dir`). A missing default is "API only"; a missing explicit value is a configuration error. |
| `TLS_CERT`, `TLS_KEY` | unset | `mbr-config` `TlsArgs` | PEM certificate chain and private key. Both or neither. |
| `TLS_REDIRECT_PORT` | unset | `mbr-config` `TlsArgs` | Plain-HTTP port that answers 308 to `https://`. |
| `PROXY_PROTOCOL_TRUSTED` | unset | `mbr-config` `TlsArgs` | Comma-separated CIDRs allowed to send a PROXY protocol v2 header. |
| `SHUTDOWN_DRAIN_TIMEOUT` | `30` | `mbr-server` `ServeOptions::from_env` | Seconds to wait for in-flight requests after SIGTERM. |
| `BODY_LIMIT_BYTES` | `4194304` (4 MiB) | `mbr-server-layers` | Request body cap; `0` disables the cap. |
| `CONCURRENCY_LIMIT` | `1024` | `mbr-server-layers` | In-flight requests before load shedding (503). Must be ≥ 1. |
| `REQUEST_TIMEOUT_SECS` | `30` | `mbr-server-layers` | Handler timeout; `0` disables. |
| `REQUEST_TIMEOUT_STATUS` | `408` | `mbr-server-layers` | Status for a timed-out request: `408`, `503` or `504`. |
| `HSTS` | `false` | `mbr-server-layers` | `true` adds `Strict-Transport-Security: max-age=63072000; includeSubDomains`. Turn on only behind TLS. |
| `CSP` | strict | `mbr-server-layers` | Replaces the default `Content-Security-Policy` (`default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'`). |
| `CORS_ALLOWED_ORIGINS` | unset | `mbr-server-layers` | Comma-separated origins; `*` is rejected because responses allow credentials. |
| `FRONTEND_URL` | unset | `mbr-server-layers` | Fallback for `CORS_ALLOWED_ORIGINS` when that is unset: the single frontend origin. Ignored when both are set. |
| `RATE_LIMIT_RPS`, `RATE_LIMIT_BURST` | unset | `mbr-server-layers` | Per-client-IP token bucket; both or neither. Unset = off. |

An unparsable value fails startup with exit code 2 and a message naming the variable, never its
value. Telemetry variables (`OTEL_*`, `<P>_LOG`, ...) are in [telemetry.md](telemetry.md); health
probes in [health.md](health.md).

## The layer stack

`Hardening::apply` wraps the router in this fixed order; a request passes top to bottom, a
response bottom to top.

```
request ──▶ 1 body limit            413 payload_too_large (Content-Length or streamed)
            2 load shed             503 overloaded, Retry-After: 2
              concurrency limit
              rate limit            429 rate_limited, Retry-After: <secs>     (RATE_LIMIT_*)
              timeout               408 request_timeout                        (REQUEST_TIMEOUT_*)
            3 metrics               http_requests_total, http_request_duration_seconds
            4 trace                 "{METHOD} {route}" spans, OTel HTTP conventions
            5 security headers      nosniff, DENY, CSP, COOP, Referrer-Policy, (HSTS)
            6 compression           br / gzip for bodies ≥ 1 KiB
            7 request id            fresh 32-hex x-request-id, inbound value dropped
            8 CORS                  allow-list from CORS_ALLOWED_ORIGINS / FRONTEND_URL
            9 origin gate           403 cross_site_request / origin_not_allowed on mutations
            ▼ your Router (and the SPA fallback)
```

Error bodies are `mbr-errors` problem documents (`application/problem+json`) with the code shown.
Responses from layers 1–2 are produced before the request id, trace and metrics layers run, so
they carry no `x-request-id` and are not counted; they appear in one `warn!` from
`mbr_server_layers::overload` with `status`, `path` and `method`.

### Why 408 for a timeout

A 504 says "an upstream did not answer" and 503 says "come back later"; both make load balancers
and clients retry or mark the backend down. A handler that exceeded its own budget is neither, so
the default is 408 with no `Retry-After`. Services behind a proxy that treats 408 as a client
fault can set `REQUEST_TIMEOUT_STATUS=504` or `503`.

### Opting out

Every layer has a builder switch on `Hardening::new()`, applied before `apply`:

| Layer | Off switch |
|---|---|
| body limit | `.body_limit(None)` or `BODY_LIMIT_BYTES=0` |
| timeout | `.timeout(None)` or `REQUEST_TIMEOUT_SECS=0` |
| metrics | not added unless `.metrics(&registry)` is called |
| trace | `.trace(false)` |
| security headers | `.security_headers(None)`; or set a header in the handler, the layer never overwrites one that is present |
| compression | `.compression(false)` |
| request id | `.request_id(None)` |
| CORS | leave `CORS_ALLOWED_ORIGINS`/`FRONTEND_URL` unset or `.cors(None)` |
| origin gate | not added unless `.origin_policy(Some(..))` is called |
| rate limit | leave `RATE_LIMIT_*` unset, `.rate_limit(None)`, or build without the `rate-limit` feature |

Concurrency limiting and load shedding cannot be switched off; raise `CONCURRENCY_LIMIT` instead.

## Shutdown

`mbr_server::shutdown_signal()` resolves on SIGTERM or Ctrl-C. `serve_with` then:

1. flips the `serving` readiness flag, so `/readyz` answers 503 and Kubernetes stops routing;
2. stops accepting; new connections are refused;
3. waits up to `SHUTDOWN_DRAIN_TIMEOUT` for in-flight requests to finish (`info "draining"`, then
   `info "stopped"` or `warn "drain timeout"`);
4. runs `on_shutdown` hooks, then flushes the telemetry guard;
5. returns `Ok(())`, so the process exits 0.

Set the pod's `terminationGracePeriodSeconds` above the drain timeout plus the telemetry flush.

## Idle connections and limits

`serve` closes connections that do nothing. The defaults suit most services; change them on `ServeOptions`:

| `ServeOptions` | Default | What it does |
|---|---|---|
| `header_read_timeout` | 10 s | Time to send a request head. On HTTP/1 it also runs between requests. |
| `idle_timeout` | 60 s | Closes a connection without an open request. On HTTP/1 the shorter of this and `header_read_timeout` counts. `None` turns it off. |
| `http2_ping_interval` | 30 s | Pings an HTTP/2 connection that has been quiet this long. `None` turns pings off. |
| `http2_ping_timeout` | 10 s | Drops an HTTP/2 peer that hasn't answered a ping by then, also in the middle of a response. Raise it if clients download over very slow links. |
| `max_connections` | no limit | Lets further connections wait until one closes. |

A request is open until its whole response has been written, so event streams, slow handlers and
slow downloads aren't idle. WebSockets are exempt from the idle time and the pings.

Set `max_connections` on a server that is reachable from the internet, below the process's file
descriptor limit (`ulimit -n`): without it, many connections or requests held open can use up every descriptor.

```rust
let opts = ServeOptions::from_env()?.max_connections(1_000);
```

Event streams and WebSockets hold a slot for as long as they are connected. At the limit, health
probes on the same port wait too, and Kubernetes may restart the pod; leave room, or serve the
probes on a second listener. With `TlsListener`, connections still in the handshake don't count;
`max_concurrent_handshakes` bounds those.

## TLS, PROXY protocol and redirects

Most services terminate TLS at the ingress and run plain HTTP in the pod. For the edge case
(a `LoadBalancer` Service, a bare VM, mTLS to the pod) enable the `tls` feature of `mbr-server`:

- `TLS_CERT` + `TLS_KEY` (PEM). `TlsAcceptorConfig::from_config(&tls)` builds a rustls 1.3-only
  server (aws-lc-rs, no early data) with ALPN `h2` then `http/1.1`. Unreadable files or a bad PEM are
  configuration errors (exit 2); a port in use is a dependency error (exit 3).
- Handshakes run in their own tasks, at most 1024 at a time (`max_concurrent_handshakes`), each
  with a 10 s deadline (`handshake_timeout`). Excess clients wait; a silent client is dropped.
- `PROXY_PROTOCOL_TRUSTED=10.0.0.0/8` makes the listener expect a PROXY protocol **v2** header
  from those peers and report the original client address in `ConnectInfo`. A peer outside the
  list is closed before any read; a trusted peer without a header is closed too. v1 (text)
  headers are refused. Leave it unset when nothing in front of you speaks PROXY protocol.
- `TLS_REDIRECT_PORT=8080` runs `RedirectListener` on that port: every request gets
  `308 Location: https://<host>[:port]<path?query>` with `Cache-Control: no-store`; a request
  without a valid `Host` gets 400. Set `HSTS=true` alongside.

The example service wires all three; `cargo run -p example-service -- --help` lists the flags.

## Serving a frontend

`mbr-spa` serves a built single-page app from the same port as the API, so one image and one
Service cover both. Mount it as the router's fallback **after** the API routes, and before
`Hardening::apply` so the headers and limits cover it.

| Situation | What to do |
|---|---|
| API-only service | Nothing. With no `./dist` and no `STATIC_DIR`, `try_from_args` returns `None` and logs `no static dir; API only`. |
| SPA built into the image at `./dist` | Nothing; the default picks it up. The Dockerfile template copies `dist/` next to the binary. |
| SPA in another path or a mounted volume | `STATIC_DIR=/srv/web`. The directory must contain `index.html` or startup fails with exit 2. |
| Frontend on its own origin (Vite dev server, separate ingress) | Do not mount the SPA; set `CORS_ALLOWED_ORIGINS` (or `FRONTEND_URL`) to that origin. |
| Frontend calls an API prefix other than `/api/` | `StaticSite::new(dir)?.api_prefixes(["/graphql"])` so misses there are JSON 404s, never `index.html`. |

Resolution order for a `GET`: hidden or `..` segments → 404; API prefixes → JSON 404; existing file
→ served (`/assets/` immutable for a year, others 1 h, `.br`/`.gz` siblings used when accepted);
`<path>.html`; `404.html` as 404; else `index.html` (history fallback). Non-`GET`/`HEAD` → 405.

## Testing a service

`mbr_server::spawn(router)` binds `127.0.0.1:0` and returns a `ServerHandle` (`addr()`, `url(path)`,
`shutdown().await`; dropping it aborts the server) running the production accept loop. For most
handler tests `mbr_testkit_http::oneshot` on the router is enough and needs no port. The example
service's `tests/graceful_shutdown.rs` shows the process-level check: start the binary on port 0,
read the bound address from its banner, hold a slow request open, `kill -TERM`, and assert the
response completes and the exit code is 0.
