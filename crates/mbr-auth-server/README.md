# mbr-auth-server

An OAuth 2.1 authorisation server for MCP services: clients such as Claude Code and MCP
Inspector discover it, register, send the person to your consent page, and come back with an
access token scoped to what was approved. One scope declaration on each tool, route and GraphQL
field is enforced the same way on every surface, and missing scopes trigger a step-up.

```toml
[dependencies]
mbr-auth-server = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["mcp", "mem"] }
```

Guide: [`docs/guides/mcp-auth-server.md`](../../docs/guides/mcp-auth-server.md). Spec:
[`specs/033-mcp-auth-server`](../../specs/033-mcp-auth-server/spec.md). It follows the MCP
authorization specification (revision 2025-11-25): RFC 8414 and RFC 9728 metadata, PKCE `S256`,
RFC 8707 resources, dynamic registration and client ID metadata documents.

## The short path: `McpApp`

Declare scopes, tag each tool, mount it. `McpApp` checks every tool names a declared scope (or
is public), adds the bearer layer, the step-up check and the protected-resource metadata, hides
tools the caller can't use, and merges in the OAuth endpoints.

```rust,no_run
# use rmcp::{ServerHandler, handler::server::router::tool::ToolRouter, model::*, tool, tool_handler, tool_router};
use mbr_auth_server::mcp::{McpApp, mcp_public, mcp_scopes};
use mbr_auth_server::{AuthorizationServer, Consent, ConsentRequest, MemGrantStore};
use url::Url;

# #[derive(Clone)] struct Lore { router: ToolRouter<Self> }
#[tool_router]
impl Lore {
#   fn new() -> Self { Self { router: Self::tool_router() } }
    #[tool(description = "Server version", meta = mcp_public())]
    fn version(&self) -> String { "1.0".into() }
    #[tool(description = "Search lore", meta = mcp_scopes(["lore:read"]))]
    fn search(&self) -> String { "…".into() }
}
mbr_auth_server::tool_catalog!(Lore);
# #[tool_handler(router = self.router)] impl ServerHandler for Lore {}

struct Page; // your signed-in consent screen
impl Consent for Page {
    fn start(&self, req: &ConsentRequest) -> Url {
        Url::parse(&format!("https://lore.example/consent?req={}", req.id)).unwrap()
    }
}

fn app() -> Result<axum::Router, mbr_auth_server::AuthzError> {
    let authz = AuthorizationServer::builder(
        Url::parse("https://lore.example").unwrap(),
        Url::parse("https://lore.example/mcp").unwrap(),
    )
    .default_scope("lore:read", "Read your lore")
    .scope("lore:write", "Change your lore").includes(["lore:read"])
    .consent(Page)
    .store(MemGrantStore::new()) // PgGrantStore in production
    .finish()?;
    McpApp::builder(&authz).server("/mcp", Lore::new).finish()
}
```

Your consent page calls `authz.consent_view(id, Some(subject))` to show the client and scopes
(new ones marked on a step-up) and `authz.decide(id, Decision::approve(subject))` on submit,
then redirects to the URL it returns.

## The manual path

The same pieces by hand, for an existing `mbr-mcp-http` mount, REST routes and GraphQL
(feature `graphql`: `GrantContext` and `ScopeGuard`).

```rust,no_run
# use rmcp::{ServerHandler, handler::server::router::tool::ToolRouter, model::*, tool, tool_handler, tool_router};
# use mbr_auth_server::mcp::mcp_scopes;
# #[derive(Clone)] struct Lore { router: ToolRouter<Self> }
# #[tool_router] impl Lore {
#   fn new() -> Self { Self { router: Self::tool_router() } }
#   #[tool(description = "Search lore", meta = mcp_scopes(["lore:read"]))] fn search(&self) -> String { "…".into() }
# }
# mbr_auth_server::tool_catalog!(Lore);
# #[tool_handler(router = self.router)] impl ServerHandler for Lore {}
use std::sync::Arc;

use axum::{Router, routing::post};
use mbr_auth_server::mcp::{Scoped, ToolCatalog, ToolScopes};
use mbr_auth_server::{AuthorizationServer, GrantIdentity};
use mbr_mcp_http::{HttpConfig, Layers, MountTable};
use url::Url;

fn app(authz: &AuthorizationServer) -> Result<Router, Box<dyn std::error::Error>> {
    let resource = Url::parse("https://lore.example/mcp")?;
    let scopes = Arc::new(ToolScopes::from_tools(&Lore::tools(), authz.catalog())?);
    let mcp = MountTable::new(HttpConfig::default().allowed_hosts(["lore.example"]))
        .add("/mcp", move || Scoped::new(Lore::new(), Arc::clone(&scopes)))?
        .layers(Layers {
            auth: Some(authz.bearer_layer(&resource)),
            metadata: Some(authz.protected_resource_route(&resource)),
            ..Layers::default()
        })
        .into_router()?;
    let api = Router::new()
        .route("/api/lore", post(|who: GrantIdentity| async move { who.subject }))
        .route_layer(authz.require_scope("lore:write")) // 403 insufficient_scope
        .layer(authz.bearer(&resource));
    Ok(authz.router().merge(mcp).merge(api))
}
```

`Scoped` filters `tools/list` and refuses calls with JSON-RPC `-32003`; `McpApp` adds the HTTP
step-up check in front so clients get `403` and re-authenticate instead.

## Features

| Feature | Adds |
|---|---|
| `axum` | `router()`, `bearer` / `optional_bearer` / `require_scope` layers, the `GrantIdentity` extractor |
| `mcp` | `McpApp`, `Scoped`, `ToolScopes`, `mcp_scopes` / `mcp_public`, `tool_catalog!`, the step-up check |
| `graphql` | `GrantContext` and the `ScopeGuard` field guard |
| `client-metadata` | client ID metadata documents (`client_id` as an `https` URL), with SSRF guards |
| `mem` | `MemGrantStore` (tests, single replica) |
| `otel` | OpenTelemetry counters (`mbr_authz.*`) |

Postgres: `mbr-auth-store-postgres` feature `server` gives `PgGrantStore`.

