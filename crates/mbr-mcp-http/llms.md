## Purpose
Serve rmcp MCP servers over streamable HTTP inside an axum / 005 `mbr-server` app. `MountTable::new(HttpConfig)` maps paths to server factories (`.add("/mcp/a", || MyServer::new())?`, one `StreamableHttpService` with a `LocalSessionManager` per path); duplicate paths (after dropping a trailing `/`) fail with `Error::DuplicatePath` before anything binds. `.layers(Layers { auth, health, metadata, body_limit })` wraps only the MCP routes, and `.into_router()?` returns a router you `merge` into the app, leaving 005's `/healthz` and `/readyz` alone. Defaults are hardened: loopback `Host` values only, no browser origins, a 1 MiB body cap, and `Error::AuthRequired` unless an auth layer is set or `HttpConfig::allow_unauthenticated()` is called. `layers::bearer_auth(SecretString)` is a constant-time (`subtle`) bearer check that answers `401` with `WWW-Authenticate: Bearer realm="mcp"`. Inside a tool, `identity_from_context::<T>(&ctx)` reads whatever an auth layer put into the request extensions (006's `Identity`, a `BearerToken`), and the `Tokens` port (`FixedToken` for stdio, `BearerFromRequest` for HTTP) gives the caller's token.

## When not to use
- Do not use for stdio servers; that is `mbr-mcp-core::bootstrap::serve_stdio` and needs no axum.
- Do not call `HttpConfig::allow_unauthenticated()` outside tests or a loopback-only dev server: anyone who reaches the port can call every tool.
- Do not set `allowed_hosts([])`: an empty list disables `Host` validation (rmcp behaviour) and only logs a warning. Behind a reverse proxy, list the external `Host` instead.
- Do not implement the OAuth authorisation flow here. For OAuth clients such as Claude Code, use `mbr-auth-server`: `Layers { auth: Some(authz.bearer_layer(&resource)), metadata: Some(authz.protected_resource_route(&resource)), .. }`, merged with `authz.router()`, or `mbr_auth_server::mcp::McpApp`, which wires both plus scopes and step-up.
- Do not bind address or port here; that is 002 `ListenArgs` (`--host 127.0.0.1`).

## Features
No cargo features. Everything is on by default: `MountTable`, `HttpConfig` (+ `DEFAULT_BODY_LIMIT`), `Layers`, `AuthLayer` (`tower::util::BoxCloneSyncServiceLayer` over axum's `Route`; box your own layer with `BoxCloneSyncServiceLayer::new`), `layers::bearer_auth`, `BearerToken`, `bearer_from_parts`, `identity_from_context`, `Tokens`, `FixedToken`, `BearerFromRequest`, `Error`, `Result`.

## Environment
The crate reads no environment variables. Resolve the bearer through 002 so the `_FILE` / `_BASE64` forms work:

| Variable | Default | Meaning |
|---|---|---|
| `<PREFIX>_MCP_TOKEN` (`_FILE`, `_BASE64`) | required by convention | Shared bearer for `bearer_auth`, read with `mbr_config::env::secret` |
| `HOST` / `PORT` | `0.0.0.0` / `8080` | 002 `ListenArgs`; pass `--host 127.0.0.1` unless a proxy fronts the service |

## Wiring example
```rust
use mbr_mcp_http::{HttpConfig, Layers, MountTable, layers::bearer_auth, identity_from_context};

async fn boot(listener: tokio::net::TcpListener) -> Result<(), mbr_config::StartError> {
    let token = mbr_config::env::secret("MYAPP_MCP_TOKEN").map_err(mbr_config::StartError::other)?;
    let mcp = MountTable::new(HttpConfig::default().allowed_hosts(["mcp.example.com"]))
        .add("/mcp/docs", || DocsServer::new())
        .and_then(|t| t.add("/mcp/ops", || OpsServer::new()))   // must be the same handler type S
        .map_err(mbr_config::StartError::other)?
        .layers(Layers { auth: Some(bearer_auth(token)), ..Layers::default() })
        .into_router()
        .map_err(mbr_config::StartError::other)?;
    let app = axum::Router::new().route("/api/hello", axum::routing::get(|| async { "hi" })).merge(mcp);
    let opts = mbr_server::ServeOptions::default()
        .health(mbr_server::HealthRoutes::new(mbr_health::HealthChecks::new()));
    mbr_server::serve_with(listener, app, mbr_server::shutdown_signal(), opts).await?;
    Ok(())
}

// In a tool: the 006 identity, or the caller's bearer through the Tokens port.
let who = identity_from_context::<mbr_auth_core::Identity>(&ctx);
let token = self.tokens.token(&ctx); // Arc<dyn Tokens>: FixedToken (stdio) or BearerFromRequest (HTTP)
```

`examples/http-mount` is the runnable version (`EXAMPLE_MCP_TOKEN=... cargo run -p mbr-mcp-http --example http-mount -- --host 127.0.0.1`).

## Test adapter
No sockets: build the router and drive it with `mbr_testkit_http::oneshot` / `send_raw`. Send `Host: localhost` (rmcp rejects a request without one), `content-type: application/json` and `accept: application/json, text/event-stream`; responses are SSE, so read the `data:` line holding `result`. A tool call needs the session handshake: `initialize` → read `mcp-session-id` → `notifications/initialized` (202) → `tools/call` with `mcp-session-id` and `mcp-protocol-version`. Use `HttpConfig::default().allow_unauthenticated()` only in tests, or `bearer_auth` with a constant token. To fake 006, box an `axum::middleware::from_fn` that inserts your identity type as the `auth` layer and assert it with `identity_from_context`. For a real socket, `mbr_server::spawn_with(router, opts)` plus `reqwest`, as `tests/http_mount_example.rs` does.
