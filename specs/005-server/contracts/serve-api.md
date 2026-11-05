# Contract: `mbr_server::serve` API

## Signatures
```rust
pub async fn serve<A: Accept>(listener: A, router: axum::Router, shutdown: impl Future<Output = ()> + Send) -> Result<(), ServeError>;
pub async fn serve_with<A: Accept>(listener: A, router: axum::Router, shutdown: impl Future<Output = ()> + Send, opts: ServeOptions) -> Result<(), ServeError>;
pub fn shutdown_signal() -> impl Future<Output = ()> + Send;
pub fn install_crypto_provider();
pub async fn spawn(router: axum::Router) -> Result<ServerHandle, ServeError>;
pub async fn spawn_with(router: axum::Router, opts: ServeOptions) -> Result<ServerHandle, ServeError>;
```
`serve(l, r, s)` ≡ `serve_with(l, r, s, ServeOptions::default())`. The canonical adopter call is:
```rust
let listener = TcpListener::bind(cfg.listen.socket_addr()).await?;
mbr_server::serve(listener, router, mbr_server::shutdown_signal()).await?;
```

## Wire behaviour
| Aspect | Behaviour |
|---|---|
| Protocols | HTTP/1.1 and HTTP/2 (prior knowledge / ALPN) auto-detected per connection via hyper-util `auto::Builder` |
| Header read timeout | `header_read_timeout` (10 s default); connection closed silently if request head is not complete |
| `ConnectInfo<SocketAddr>` | inserted into every request's extensions; `axum::extract::ConnectInfo<SocketAddr>` extractor works |
| Accept error | per-connection errors (refused/aborted/reset) → continue; others → `warn!` once per episode, sleep 10 ms doubling to 1 s; EMFILE/ENFILE message adds `"file descriptor limit reached"` |
| Startup log | exactly one `info!(target: "mbr_server", addr = %local_addr, tls = bool, drain_timeout_secs = n, "listening")` |
| Shutdown log | `info!(target: "mbr_server", signal = "SIGTERM" \| "SIGINT", "shutdown signal received")` from `shutdown_signal`; `info!("draining", in_flight = n)` then `info!("stopped")` or `warn!("drain timeout", remaining = n)` |
| Shutdown order | readiness `serving=false` → stop accepting → drain ≤ `drain_timeout` → `on_shutdown` hooks → telemetry guard shutdown → return `Ok(())` |
| In-flight during drain | requests complete and receive their response; new connections are refused (listener dropped) |
| Return value | `Ok(())` after a clean or timed-out drain; `Err` only for bind/option errors or a panicked server task |
| Environment | `SHUTDOWN_DRAIN_TIMEOUT` (seconds, integer) read by `ServeOptions::from_lookup`; invalid → `ServeError::InvalidOption` (exit 2 via `StartError`) |

## `ServeOptions` builder
```rust
ServeOptions::default()
    .header_read_timeout(Duration)
    .drain_timeout(Duration)
    .health(HealthRoutes::new(checks))      // feature health
    .telemetry(guard)                       // feature telemetry
    .on_shutdown(|| { .. })
```
`ServeOptions::from_lookup(&lookup)` applies `SHUTDOWN_DRAIN_TIMEOUT` on top of defaults.

## `ServerHandle` (spawn)
| Method | Behaviour |
|---|---|
| `addr()` | bound `127.0.0.1:<ephemeral>` |
| `url(path)` | `format!("http://{addr}{path}")` |
| `shutdown().await` | triggers graceful shutdown with `drain_timeout` (1 s default for spawn) and awaits the task |
| `Drop` | aborts the task if `shutdown` was not awaited (no hang in tests) |

## Test obligations (`crates/mbr-server/tests/`)
1. `serve_graceful.rs`: request in flight when shutdown fires completes with 200; a new connection after shutdown is refused; `serve_with` returns `Ok(())`; `serving` readiness flips (`/readyz` 503 after shutdown begins, observed through a hook).
2. `serve_graceful.rs`: drain timeout exceeded (handler sleeps 5 s, drain 100 ms, paused clock) → returns within budget, `warn!("drain timeout")` captured.
3. `header_timeout.rs`: client connects and writes nothing → connection closed after `header_read_timeout` (paused clock), server still accepts next connection.
4. `signal.rs`: `shutdown_signal()` resolves after `kill -TERM <own pid>`; `info!` with `signal = "SIGTERM"` captured (Unix only, `#[cfg(unix)]`).
5. `spawn.rs`: `spawn` + `ServerHandle::url` + request + `shutdown` round trip; `ConnectInfo` extractor returns `127.0.0.1`.
6. `accept_backoff.rs` (unit): delay sequence 10,20,…,1000,1000; connection-kind errors yield `None`; `on_success` resets.
