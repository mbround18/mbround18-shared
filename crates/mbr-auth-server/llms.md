## Purpose
An OAuth 2.1 authorisation server for MCP services (MCP authorization, revision 2025-11-25), with one scope model enforced on rmcp tools, axum routes and GraphQL fields: `AuthorizationServer` (an HTTP-free core over the `GrantStore` and `Consent` ports) issues opaque `mat_`/`mrt_` tokens stored only as hashes, with PKCE `S256`, RFC 8707 resources, strict refresh rotation with reuse detection, RFC 9207 `iss`, dynamic registration and client ID metadata documents; `McpApp` mounts rmcp servers with the bearer layer, step-up (`403 insufficient_scope`), protected-resource metadata and filtered `tools/list` in one call; `ScopeGuard` and `require_scope` give GraphQL fields and REST routes the same answer.

## When not to use
- Do not use it to log people into your own web app; that is `mbr-auth-axum` (sessions and cookies). This crate lets *other* programs act for a signed-in person.
- Do not trust the consent page to the crate: your page must check who is signed in, show the client and scopes from `consent_view`, refuse framing, and only then call `decide`.
- Do not declare a scope on a tool, route or field that the builder does not declare; `McpApp::finish`, `ToolScopes::from_tools` and `require_scope` fail at start-up, and `ScopeGuard` fails closed.
- Do not run `MemGrantStore` behind more than one replica; use `PgGrantStore` (`mbr-auth-store-postgres`, feature `server`) and call `sweep()` on an interval.
- Do not turn on `allow_private_client_metadata()` outside tests; it removes the SSRF guard.

## Features
| Feature | Default | Adds |
|---|---|---|
| `axum` | no | `router()` (metadata, `/authorize`, `/token`, `/register`, `/revoke`), `bearer` / `optional_bearer` / `bearer_layer` / `require_scope`, `protected_resource_route`, the `GrantIdentity` extractor |
| `mcp` | no | `McpApp`, `Scoped<S>` (filtered list, `-32003` refusals), `ToolScopes`, `mcp_scopes` / `mcp_public` for `#[tool(meta = ..)]`, `tool_catalog!`; implies `axum` |
| `graphql` | no | `GrantContext` (an `mbr-graphql-axum` `RequestContext`) and `ScopeGuard` (`INSUFFICIENT_SCOPE` / `UNAUTHENTICATED` field errors); implies `axum` |
| `client-metadata` | no | `client_id` as an `https` URL: fetched without redirects, 5 s, 64 KiB, public addresses only, cached by `max-age` (5 min–24 h) |
| `mem` | no | `MemGrantStore` and the conformance target |
| `otel` | no | counters `mbr_authz.registrations`, `.authorizations`, `.tokens`, `.revocations`, `.reuse_detected`, `.scope_denials{surface}` |

## Environment
None read by the crate. The service passes its public origin (the issuer) and the resource URL of each MCP mount to `AuthorizationServer::builder`; both must be `https` except on localhost.

## Wiring example
```rust,ignore
let authz = AuthorizationServer::builder(origin, origin.join("/mcp")?)
    .default_scope("lore:read", "Read your lore")
    .scope("lore:write", "Change your lore").includes(["lore:read"])
    .consent(MyConsentPage)                 // start(&ConsentRequest) -> Url of your page
    .store(PgGrantStore::new(pool))          // after .migrate()
    .finish()?;
let app = McpApp::builder(&authz).server("/mcp", Lore::new).finish()?;   // + authz.router()
// tools: #[tool(description = "..", meta = mcp_scopes(["lore:read"]))] or meta = mcp_public()
// routes: .route_layer(authz.require_scope("lore:write")).layer(authz.bearer(&resource))
// fields: #[graphql(guard = "ScopeGuard::new(\"lore:read\")")]
```

| Endpoint | Behaviour |
|---|---|
| `GET /.well-known/oauth-authorization-server` (and `openid-configuration`) | RFC 8414 metadata |
| `GET /.well-known/oauth-protected-resource/<path>` | RFC 9728 metadata per resource |
| `GET {base}/authorize` | validates, then 303 to your consent page (or back with an error) |
| `POST {base}/token` | `authorization_code` and `refresh_token`; CORS |
| `POST {base}/register` | RFC 7591, public clients only; CORS |
| `POST {base}/revoke` | RFC 7009; ends the whole grant |

The base path defaults to `/oauth`. Lifetimes: access 1 h, codes 60 s, requests 10 min, idle grants 90 days; revocation is seen within 2 s.

## Test adapter
`MemGrantStore` with `mbr_testkit::{FakeClock, FakeRandom}` drives the whole flow without sockets (`tests/flow.rs`, `tests/security.rs`); `mbr_auth_testkit::grant_store_conformance!(name, factory)` (feature `server`) runs the store contract against any adapter. `cargo run --example mcp-demo --features mcp,graphql,mem,client-metadata` serves `http://localhost:8787/mcp` for Claude Code and MCP Inspector.
