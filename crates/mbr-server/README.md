# mbr-server

Boot an axum router in one call: hyper-util accept loop (HTTP/1.1 + HTTP/2), SIGTERM/Ctrl-C
signal, graceful drain with a readiness flip, `mbr-health` probes, `mbr-telemetry` flush, a
loopback `spawn` for tests and (feature `tls`) a rustls 1.3 listener with PROXY protocol v2 and an
HTTPS redirect listener.

```toml
[dependencies]
mbr-server = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.7" }
```

```rust
use mbr_server::{HealthRoutes, ServeOptions, serve_with, shutdown_signal};

let opts = ServeOptions::from_env()?                       // SHUTDOWN_DRAIN_TIMEOUT
    .health(HealthRoutes::new(mbr_health::HealthChecks::new()))
    .telemetry(guard);
let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
serve_with(listener, router, shutdown_signal(), opts).await?;
```

Connections that send nothing, stay idle for 60 s or stop answering HTTP/2 pings are closed; event
streams, long responses and WebSockets are not. `ServeOptions::max_connections` caps how many are
held at once (no limit by default).

Features: `health` and `telemetry` (default), `tls`. Full wiring with config, hardening and an SPA
is the crate-level doctest and `apps/example-service`. Guide:
[`docs/guides/server.md`](../../docs/guides/server.md).
