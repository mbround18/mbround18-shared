## Purpose
Boot an axum `Router` in one call. `serve(listener, router, shutdown)` / `serve_with(.., ServeOptions)` run a hyper-util accept loop (HTTP/1.1 + HTTP/2 auto-detected, `ConnectInfo<SocketAddr>` on every request, 10 s header-read timeout, 60 s idle timeout, HTTP/2 pings every 30 s with 10 s to answer, optional `max_connections`, accept-error backoff) until the shutdown future resolves, then flip the `serving` readiness flag, stop accepting, drain in-flight requests for at most `drain_timeout` (30 s; `SHUTDOWN_DRAIN_TIMEOUT`), run `on_shutdown` hooks and flush the `mbr-telemetry` guard. `shutdown_signal()` resolves on SIGTERM or Ctrl-C. `spawn(router) -> ServerHandle` runs the same loop on `127.0.0.1:0` for tests. `ServeError` maps into `mbr_config::StartError` (bind → exit 3, bad option → exit 2). With feature `tls`, `tls::TlsListener` terminates TLS 1.3 (rustls + ring, ALPN `h2`/`http/1.1`, no early data, bounded concurrent handshakes with a deadline, optional PROXY protocol v2 from trusted CIDRs) and `tls::RedirectListener` answers plain HTTP with `308` to `https://`.

## When not to use
- Do not use it for the request-level middleware (limits, timeouts, headers, CORS); that is `mbr-server-layers`, applied to the router before `serve`.
- Do not call `axum::serve` next to it; the drain, readiness flip and telemetry flush only happen inside `serve_with`.
- Do not terminate TLS here when the ingress already does; the `tls` feature is for `LoadBalancer` Services, VMs and mTLS-to-pod.
- Do not use `spawn` for handler tests that need no port; `mbr_testkit_http::oneshot` is cheaper.

## Features
- `health` (default): `HealthRoutes::new(HealthChecksBuilder)` mounts `mbr-health` probes with a hard `serving` check that `serve` controls; `ServeOptions::health(..)`.
- `telemetry` (default): `ServeOptions::telemetry(Guard)` shuts the `mbr-telemetry` guard down after the drain.
- `tls`: `mbr_server::tls::{TlsListener, TlsAcceptorConfig, RedirectListener, redirect_router, proxy}` and `TlsError`; pulls rustls, tokio-rustls, rustls-pki-types and ipnet. Without it the crate has no rustls dependency.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `SHUTDOWN_DRAIN_TIMEOUT` | `30` | Seconds `ServeOptions::from_env()` / `from_lookup` wait for in-flight requests; not an integer → `ServeError::InvalidOption` (exit 2) |

Set in code only: `ServeOptions::{header_read_timeout, idle_timeout, http2_ping_interval, http2_ping_timeout, max_connections}`. A request is open until its response is written, so event streams, slow downloads and WebSockets are never idle. Set `max_connections` on internet-facing servers; at the limit health probes on the same port wait too.

TLS and listen settings come from `mbr-config` (`ListenArgs`: `HOST`, `PORT`; `TlsArgs`: `TLS_CERT`, `TLS_KEY`, `TLS_REDIRECT_PORT`, `PROXY_PROTOCOL_TRUSTED`) via `TlsAcceptorConfig::from_config(&TlsConfig)`.

## Wiring example
```rust
use mbr_config::StartError;
use mbr_health::HealthChecks;
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};

async fn run(router: axum::Router, guard: mbr_telemetry::Guard) -> Result<(), StartError> {
    let opts = ServeOptions::from_env()?                    // SHUTDOWN_DRAIN_TIMEOUT
        .health(HealthRoutes::new(HealthChecks::new()))     // /healthz, /readyz (+ `serving`)
        .telemetry(guard)                                   // flushed after the drain
        .on_shutdown(|| tracing::info!("bye"));
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080")
        .await
        .map_err(|e| StartError::dependency("bind 0.0.0.0:8080", e))?;
    serve_with(listener, router, shutdown_signal(), opts).await?;
    Ok(())
}
// TLS (feature `tls`): let cfg = TlsAcceptorConfig::from_config(&tls_config)?;
//   serve_with(TlsListener::new(listener, &cfg)?, router, shutdown_signal(), opts).await?;
//   RedirectListener::bind(http_addr).await?.redirect_target_port(443).serve(shutdown_signal())
```
Logs: one `info!(target: "mbr_server", addr, tls, drain_timeout_secs, "listening")`, then `"draining"` and `"stopped"` or `warn!("drain timeout", remaining)`.

## Test adapter
`mbr_server::spawn(router).await? -> ServerHandle`: `addr()`, `url("/path")`, `shutdown().await` (1 s drain, `SPAWN_DRAIN_TIMEOUT`); dropping the handle aborts the task so a forgotten shutdown never hangs. `spawn_with(router, ServeOptions)` for custom options. The `Accept` trait (`TcpListener`, `TlsListener`) lets a test hand in its own listener; `tls::proxy::parse_v2(&bytes)` is a pure function for PROXY header tests.
