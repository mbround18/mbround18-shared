# mbr-mcp-http

Mount one or more rmcp MCP servers over streamable HTTP inside an axum app, with hardened
defaults: loopback `Host` only, auth required, constant-time bearer check.

```toml
[dependencies]
mbr-mcp-http = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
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

See [`llms.md`](llms.md), [`examples/http-mount`](examples/http-mount/main.rs) and
[`docs/guides/mcp.md`](../../docs/guides/mcp.md).
