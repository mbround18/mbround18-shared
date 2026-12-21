# mbr-mcp-http

Mount one or more rmcp MCP servers over streamable HTTP inside an axum app, with hardened
defaults: loopback `Host` only, auth required, constant-time bearer check.

```toml
[dependencies]
mbr-mcp-http = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

## What is in the box

- `MountTable`: one service per path, duplicate paths rejected at startup, merges into a 005 app.
- `HttpConfig`: `allowed_hosts`, `allowed_origins`, `body_limit`, and the explicit
  `allow_unauthenticated()` opt-out.
- `Layers`: auth, per-mount health, OAuth resource metadata and body limit, around MCP routes only.
- `layers::bearer_auth`: `401` + `WWW-Authenticate: Bearer realm="mcp"`; the token is a
  `SecretString` and never logged.
- `identity_from_context`, `bearer_from_parts` and the `Tokens` port (`FixedToken`,
  `BearerFromRequest`) for tools.

## OAuth clients

A shared bearer suits machine-to-machine calls. For clients that sign people in (Claude Code,
MCP Inspector), `mbr-auth-server` provides the authorisation server and fills the same hooks:

```rust,ignore
let resource = Url::parse("https://lore.example/mcp")?;
let mcp = MountTable::new(HttpConfig::default().allowed_hosts(["lore.example"]))
    .add("/mcp", Lore::new)?
    .layers(Layers {
        auth: Some(authz.bearer_layer(&resource)),                 // GrantIdentity in extensions
        metadata: Some(authz.protected_resource_route(&resource)), // RFC 9728, outside auth
        ..Layers::default()
    })
    .into_router()?;
let app = authz.router().merge(mcp); // discovery, /authorize, /token, /register, /revoke
```

Tools then read `identity_from_context::<mbr_auth_server::GrantIdentity>(&ctx)`. To declare
scopes on tools, filter `tools/list` and get the step-up answer, mount through
`mbr_auth_server::mcp::McpApp` instead; see
[`docs/guides/mcp-auth-server.md`](../../docs/guides/mcp-auth-server.md).

See [`llms.md`](llms.md), [`examples/http-mount`](examples/http-mount/main.rs) and
[`docs/guides/mcp.md`](../../docs/guides/mcp.md).
