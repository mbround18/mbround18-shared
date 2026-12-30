# Signing MCP clients in with mbr-auth-server

`mbr-auth-server` lets programs such as Claude Code and MCP Inspector act for a person who signs
in to your service. The client discovers your server, registers itself, sends the person to
your consent page, and comes back with an access token. Each token is tied to one MCP endpoint
and carries the scopes the person approved.

This guide covers:
- wiring it up;
- your consent page's duties;
- declaring scopes;
- running it in production.

The crate's [README](../../crates/mbr-auth-server/README.md) has both wiring paths as code that
compiles.

To write a client of your own that runs on the person's computer, use `mbr-auth-native`; see
[native-sign-in.md](native-sign-in.md).

## How a client gets in

1. The client calls your MCP endpoint without a token and gets `401` with a
   `WWW-Authenticate` header naming the protected-resource metadata.
2. It reads that document (RFC 9728), then your authorisation-server metadata (RFC 8414).
3. It registers (RFC 7591), or uses an `https` URL as its `client_id` (a client ID metadata
   document, feature `client-metadata`).
4. It sends the person to `/oauth/authorize`. The server checks the request (PKCE `S256`, an
   exact redirect address, a known resource) and redirects to **your consent page**.
5. Your page approves or declines through `decide`, and the person goes back to the client
   with a code.
6. The client exchanges the code at `/oauth/token` for an access token (1 hour) and a refresh
   token. Each refresh replaces both.

## Wiring

**`McpApp` (recommended).** Use it when the MCP server is the main surface:

```rust,ignore
let app = McpApp::builder(&authz)
    .server("/mcp", Lore::new)        // repeat per mount
    .http_config(HttpConfig::default().allowed_hosts(["lore.example"]))
    .finish()?;                        // includes authz.router()
```

It checks every tool at start-up, and it adds:
- the bearer layer;
- the step-up check;
- the per-mount metadata;
- `tools/list` filtering;
- the OAuth endpoints.

**Manual.** Use it when you already have an `mbr-mcp-http` mount, or need different layers:
- `authz.bearer_layer(&resource)` goes in `Layers.auth`.
- `authz.protected_resource_route(&resource)` goes in `Layers.metadata`.
- Wrap each server in `Scoped::new(server, scopes)`.
- Merge `authz.router()`.

The manual path has no HTTP step-up check: a client calling a tool it lacks scopes for gets
JSON-RPC `-32003` instead of `403`, so it won't offer to re-authenticate.

Each MCP mount is its own **resource**: `https://lore.example/mcp` and
`https://lore.example/admin/mcp` take separate tokens. `McpApp` registers each mount's
resource. When wiring by hand, pass the first to the builder and add the others with
`authz.add_resource(url)`.

## Your consent page

The crate never sees who is signed in; your page is the security boundary. When it loads with
`?req=<id>`:

1. **Check who is signed in.** Send the person to your normal sign-in if needed, then come
   back to the same URL.
2. **Show the request.** Call `authz.consent_view(id, Some(subject))`. It returns:
   - the client's name and the host it redirects to;
   - the resource;
   - each scope with its description, `already_granted` marking those the person approved
     before. On a step-up, highlight the new ones.

   Treat the client name as untrusted text and escape it.
3. **Refuse framing.** Send `X-Frame-Options: DENY` and `Content-Security-Policy:
   frame-ancestors 'none'`, plus `Cache-Control: no-store`. Otherwise another site could load
   the page in a frame and trick a click (clickjacking).
4. **Decide on POST only,** with your CSRF protection. Call one of:
   - `authz.decide(id, Decision::approve(subject))` to approve everything requested;
   - `Decision::Approve { subject, scopes: Some(subset), extra }` to approve fewer. The subset
     must be non-empty and drawn from the requested scopes.
   - `Decision::Deny` to decline.

   `extra` is your own JSON (up to 16 KiB). It comes back on every verified call as
   `GrantIdentity.extra`.
5. **Redirect** with `303` to the URL `decide` returns.

Requests expire after 10 minutes, and each can be decided once.

`Consent::error_page` may return a page of yours for errors that can't be sent back to the
client, such as an unknown client or a bad redirect address. Without one, the server answers
`400` with plain text.

## Scopes

Declare every scope on the builder. `default_scope` marks one granted when a client asks for
none:

```rust,ignore
.default_scope("lore:read", "Read your lore")
.scope("lore:write", "Change your lore").includes(["lore:read"])
.scope("admin", "Administer the desk").includes(["lore:write"])
```

**Inclusion** means holding `admin` satisfies `lore:write` and `lore:read`. A cycle fails
`finish()` and names the loop.

Then tag each surface with the scope it needs:

| Surface | Declaration | Refusal |
|---|---|---|
| rmcp tool | `#[tool(meta = mcp_scopes(["lore:write"]))]`, or `meta = mcp_public()` | hidden from `tools/list`. Over HTTP through `McpApp`: `403` with `WWW-Authenticate: Bearer error="insufficient_scope", scope="<held> <needed>"`. On the server itself: JSON-RPC `-32003` |
| axum route | `.route_layer(authz.require_scope("lore:write"))` inside `.layer(authz.bearer(&resource))` | `403 insufficient_scope` |
| GraphQL field | `#[graphql(guard = "ScopeGuard::new(\"lore:write\")")]`, with `GrantContext` on the app | a field error with `extensions.code = "INSUFFICIENT_SCOPE"`; the other fields still resolve |

These mistakes are caught at start-up:
- a tool with neither tag, or with both;
- an empty scope list;
- a scope the builder doesn't declare.

`McpApp::finish` and `ToolScopes::from_tools` name the tool, and `require_scope` panics. A
`ScopeGuard` naming an undeclared scope refuses every caller, and logs an error.
`ScopeGuard::declared()` lists every scope the guards named, so a test can check them all.

In a handler, `GrantIdentity` gives you:
- `subject`, `client_id` and `client_name`;
- `scopes`, the scopes as granted;
- `effective_scopes()`, with inclusion applied;
- `has(scope)`, `require(scope)` and `extra`.

Over MCP, read it with `identity_from_context::<GrantIdentity>(&ctx)`. In axum it is an
extractor; take it as `Option<GrantIdentity>` behind `optional_bearer`.

### Step-up

A client holding `lore:read` that calls a `lore:write` tool gets `403` with
`scope="lore:read lore:write"`. A conforming client sends the person back through consent.
There `consent_view` marks `lore:read` as already granted and `lore:write` as new. Approving
creates a new grant and ends the old one as `superseded`.

## Lifetimes and revocation

| Item | Lifetime |
|---|---|
| Pending request | 10 min (`request_ttl`) |
| Code | 60 s, single use (`code_ttl`) |
| Access token | 1 h (`access_ttl`) |
| Grant left unused | ends after 90 days (`idle_limit`) |
| Grant overall | no limit unless `max_lifetime` is set |
| Unused dynamic client | removed after 24 h (`unused_client_after`) |

These events end the whole grant, so every token from it stops working:
- reusing a code;
- reusing a refresh token;
- `/oauth/revoke`, called with either token;
- `authz.revoke_grant(id)`;
- a step-up that supersedes the grant.

Verification is cached for 2 seconds, so a revocation takes effect within 2 seconds on every
replica.

To build a "connected apps" page:
- `authz.grants_for(subject)` lists the person's active grants, with client name, scopes,
  created and last-used times;
- `revoke_grant` ends one.

## Production

- **Store.** Use `PgGrantStore` from `mbr-auth-store-postgres` (feature `server`). It can share
  your pool. Run its migrations at start-up:

  ```rust,ignore
  let grants = PgGrantStore::new(pool.clone());
  grants.migrate().await?; // the authz_* tables, tracked in _sqlx_migrations_authz
  ```

  It implements `HealthCheck` as `auth-store-postgres-grants`. Keep `MemGrantStore` for tests
  and single-replica demos.
- **Sweep.** Call `sweep()` on an interval. It removes expired requests, codes and access
  tokens, ends idle or over-age grants, deletes grants ended more than 30 days ago, and drops
  unused dynamic clients:

  ```rust,ignore
  let authz = authz.clone();
  tokio::spawn(async move {
      let mut tick = tokio::time::interval(std::time::Duration::from_secs(15 * 60));
      loop {
          tick.tick().await;
          if let Err(e) = authz.sweep().await {
              tracing::warn!(error = %e, "authz sweep failed");
          }
      }
  });
  ```

  Running it on every replica is safe.
- **Origins.** The issuer and every resource must be `https`; `http` is allowed only on
  localhost. Behind a proxy, list the external host in `HttpConfig::allowed_hosts`.
- **Client metadata documents** (feature `client-metadata`). These are fetched over `https`
  only, with no redirects, a 5-second timeout and a 64 KiB cap. A host that resolves to a
  private, loopback or link-local address is refused. Documents are cached by `max-age`
  (5 minutes to 24 hours), and a failed refetch reuses the last copy for up to an hour.
- **Telemetry.** These spans carry the client ID and the outcome, and never a token, code,
  verifier, `state` or challenge:
  - `authz.register`
  - `authz.authorize`
  - `authz.decide`
  - `authz.token`
  - `authz.revoke`
  - `authz.verify`
  - `authz.scope_check`

  Feature `otel` adds the `mbr_authz.*` counters.

## Trying it with real clients

```sh
cargo run -p mbr-auth-server --example mcp-demo --features mcp,graphql,mem,client-metadata
```

The demo serves `http://localhost:8787/mcp` with three tools: `whoami` (public), `search_lore`
(`lore:read`) and `write_lore` (`lore:write`). Its consent page approves as `demo` and lets you
untick scopes, and `/grants` revokes.

- **Claude Code.** Run `claude mcp add --transport http demo http://localhost:8787/mcp`, then
  `/mcp` to authenticate, then ask it to call `whoami`.
- **MCP Inspector.** Run `npx @modelcontextprotocol/inspector` and connect to the same URL.
- **Step-up.** Approve only `lore:read`, then ask Claude Code to write lore. It is asked to
  re-authenticate, and the consent page marks `lore:write` as new.
