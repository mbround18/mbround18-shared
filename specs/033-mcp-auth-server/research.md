# Research: mbr-auth-server

Decisions for spec 033. Each gives the decision, why, and what was rejected.

## R1. Target: MCP authorization, revision 2025-11-25

Read on 2026-12-21 (modelcontextprotocol.io, `2025-11-25/basic/authorization`). The server-side rules that shape this design:
- **Discovery.** The resource answers 401 with `WWW-Authenticate: Bearer resource_metadata="…"` and SHOULD add `scope`. Protected-resource metadata (RFC 9728) MUST list `authorization_servers`. Clients try the path-suffixed well-known URL first (`/.well-known/oauth-protected-resource/<path>`), then the root.
- **Server metadata.** RFC 8414 or OpenID discovery. For an issuer with a path, clients try `/.well-known/oauth-authorization-server/<path>` first.
- **PKCE.** Clients refuse to continue if `code_challenge_methods_supported` is absent, so it is always published, as `["S256"]`.
- **Registration.** Clients prefer client ID metadata documents (advertised by `client_id_metadata_document_supported: true`), then dynamic registration if a `registration_endpoint` exists. The server MUST check that the document's `client_id` equals its URL exactly and that the request's `redirect_uri` is in its `redirect_uris`. It SHOULD cache by HTTP cache headers and SHOULD consider SSRF.
- **Resource.** Clients MUST send `resource` on both the authorise and token requests. The resource MUST reject tokens not issued for it.
- **Tokens.** For public clients the server MUST rotate refresh tokens. Access tokens SHOULD be short-lived. Insufficient scope is a 403 with `error="insufficient_scope"`, the needed `scope`, and `resource_metadata`.
- **Transport.** Every endpoint is `https`. Redirect URIs are `localhost` or `https`, matched exactly against registered values. Tokens never go in a query string.

**Decision**: follow these as MUSTs, including the SHOULDs above. **Rejected**: targeting the 2025-06-18 revision, which predates client ID metadata documents that ThunderForge asked for.

## R2. Crate shape

**Decision**: one new crate, `mbr-auth-server`, with an HTTP-free core and features `axum`, `client-metadata`, `mem` and `otel`. The Postgres store goes in `mbr-auth-store-postgres` (feature `server`) and the conformance macro in `mbr-auth-testkit` (feature `server`).

**Why**: Principle I needs the protocol usable without HTTP, and the other auth store ports already live in those crates. The service mounts the router; tests drive the core directly.

**Rejected**: a module of `mbr-auth-axum` (pulls sign-in, cookies and passkeys into services that only issue tokens, and the reverse); a separate axum crate (see plan Complexity Tracking).

## R3. Tokens

**Decision**:
- **Format.** Access and refresh tokens are 256-bit random values from `mbr_auth_core::random_token`, base64url, with prefixes `mat_` (access) and `mrt_` (refresh), so secret scanners can be taught them.
- **Storage.** Tokens are stored only as `TokenHash` (SHA-256), as sessions are.
- **Codes.** Same form, prefix `mac_`.
- **Verification.** Hash the presented token, then one store read.

**Why**: opaque tokens make revocation immediate (FR-012) and keep the resource and the server in one process, which is the case here. The prefixes cost nothing.

**Rejected**: JWT access tokens (they need a deny list to revoke within 5 s; they stay a later option for third-party resources); keyed HMAC hashes (SHA-256 of a 256-bit random value is already preimage-safe, and a key would add rotation work).

## R4. Refresh rotation and reuse detection

**Decision**: each grant holds a chain of refresh tokens. The store's `rotate_refresh(old_hash, new) -> Rotated | Reused { grant } | Unknown` is one atomic step:
- If `old_hash` is the grant's current token, it is replaced and the old one is kept as `rotated`.
- If `old_hash` was already rotated, the result is `Reused`, and the server ends the grant at once.
- Two concurrent refreshes with the same token: exactly one gets `Rotated`. The other gets `Reused`, which ends the grant. That is strict, by design (spec edge case).

**Why**: it is the OAuth 2.1 and MCP rule for public clients, and the atomic step is what makes the race safe. In Postgres this is `UPDATE … WHERE current_hash = $1 RETURNING`, falling back to a lookup in the rotated table.

**Rejected**: a grace window for the previous token (friendlier to flaky clients, but it weakens reuse detection; we can add it later as an option if real clients need it).

## R5. Codes

**Decision**: codes last 60 seconds and are single-use. `take_code(hash)` atomically marks a code consumed and returns it. Presenting a consumed code returns `Consumed { grant }`, and the server ends that grant (FR-009). A code is bound to its client, its redirect address, its PKCE challenge and its resource; the token request must repeat the same client, redirect and resource, and a verifier whose S256 matches.

**Rejected**: deleting codes on use; we would then lose the link back to the grant that reuse must end.

## R6. Redirect addresses

**Decision**:
- **Allowed forms.** `https` with any host, or `http` to `localhost`, `127.0.0.1` or `[::1]`. No fragment, no userinfo.
- **Matching.** Exact string comparison against a registered address. For loopback addresses the port is ignored (RFC 8252 §7.3); scheme, host, path and query must match.
- **Custom schemes** (`cursor://`) are refused for now.
- **Bad addresses.** An invalid or unregistered redirect is never redirected to. The person sees the service's error page if `Consent::error_page` gives one, or a plain-text 400.

**Rejected**: prefix or wildcard matching; custom schemes (MCP's rule is localhost or https; a service that needs one can ask for an option).

## R7. Client registration

**Decision**:
- **Dynamic registration (RFC 7591).** On by default.
  - Accepts public clients only: `token_endpoint_auth_method: "none"`, grant types `authorization_code` and `refresh_token`, response type `code`.
  - Requires `redirect_uris`; `client_name` is shown on the consent page and capped at 100 characters.
  - The client ID is a random value.
  - Clients that never got a grant are pruned after 24 hours.
  - `registration(Registration::Dynamic | MetadataDocuments | Both | None)` turns modes on and off.
- **Client ID metadata documents** (feature `client-metadata`). A `client_id` that is an `https` URL with a path is fetched:
  - limits: 5-second timeout, 64 KiB cap, no redirects;
  - only from public addresses: the resolved IP must not be loopback, private, link-local, CGNAT or unique-local, checked with `ipnet` after DNS and pinned for the connection;
  - the document's `client_id` must equal the URL exactly, and its `redirect_uris` must follow R6.
  - Documents are cached by `Cache-Control: max-age`, clamped to between 5 minutes and 24 hours. An earlier copy is reused for up to an hour if a refetch fails.
  - The consent request carries the document's host, so the page can show it (MCP: MUST display the redirect host).

**Rejected**: following redirects (an SSRF path); no cache (every authorisation would make an outbound call).

## R8. Consent

**Decision**: the `Consent` port has one required method and one optional method.
- `start(&ConsentRequest) -> Url` returns where to send the person. The service's page gets the request ID; it signs the person in its own way and shows the client name, its host, and the scopes with their plain-words text.
- `error_page(&AuthorizeError) -> Option<Url>` is optional.

The page then calls `AuthorizationServer::decide(request_id, Decision)`, where `Decision` is `Approve { subject, scopes, extra }` or `Deny`. It gets back the URL to redirect the person to: the client's address with `code` and `state`, or `error=access_denied`.

Pending requests last 10 minutes and are single-use. Scopes can be narrowed at approval, never widened. The crate never sees the service's session, so the service must make sure the person who approves is the one signed in. The guide says so, and says to protect the page against framing.

**Rejected**: the crate rendering a page (out of scope); a callback that runs inside the authorise request (the person needs time on the page).

## R9. Resource binding and scopes

**Decision**:
- **Resources.** The builder takes one or more resources (canonical URLs: lowercase scheme and host, no fragment).
  - `resource` on the authorise request must name one of them, else `invalid_target`. If it is missing and only one resource is configured, that one is used.
  - The grant stores the resource; the token request's `resource`, if given, must equal it.
  - The bearer layer is built per resource and refuses tokens for any other.
- **Scopes.**
  - Requested scopes must all be configured, else `invalid_scope`; missing means the configured default set.
  - A refresh may send a smaller `scope`, which narrows the new tokens and the grant. A larger one is `invalid_scope`.
  - `GrantIdentity::require(scope)` gives tool handlers the 403 `insufficient_scope` answer.

## R10. Verification cache and last use

**Decision**:
- **Cache.** Verified access tokens are cached in-process for 2 seconds, keyed by hash, at most 10,000 entries (oldest dropped). Revoking through this process clears that entry at once. Other processes see the revocation within 2 seconds plus the store's latency, which keeps SC-003's 5 seconds with margin.
- **Last use.** `last_used` is written at most once an hour per grant (`touch_grant`), since idle expiry counts in days. A verification checks idle expiry against the stored value.

**Rejected**: a cache crate (`moka`): a small map behind a mutex is enough at this size and adds no dependency.

## R11. Lifetimes and defaults

| Item | Default | Configurable |
|---|---|---|
| Pending request | 10 min | yes |
| Code | 60 s | yes |
| Access token | 1 h | yes |
| Refresh token | none of its own: lives while the grant lives | no |
| Grant idle limit | 90 days | yes |
| Grant maximum lifetime | none | yes (optional) |
| Unused registered client | 24 h | yes |

Expired rows are swept by `AuthorizationServer::sweep()`, which the service runs on a timer. `mbr-server` apps use a `tokio::time::interval`, as `mbr-auth-axum`'s session sweeper does.

## R12. HTTP surface

**Decision**:
- **Router.** Routes under a base path (default `/oauth`): `/authorize` (GET), `/token`, `/register` and `/revoke` (POST, form or JSON as each RFC says). Also:
  - `/.well-known/oauth-authorization-server`, with the issuer path inserted per RFC 8414;
  - `/.well-known/openid-configuration`, the same document, for clients that try it first.
- **Protected-resource metadata.** `protected_resource_metadata()` returns a `MethodRouter` for `mbr-mcp-http`'s `Layers.metadata`, which mounts it at `<mcp path>/.well-known/oauth-protected-resource`. Clients try `/.well-known/oauth-protected-resource/<mcp path>` first, so the router also serves that path.
- **CORS.** The metadata, token, register and revoke endpoints answer `Access-Control-Allow-Origin: *` with no credentials, because the MCP Inspector runs in a browser and nothing on these endpoints uses cookies. `/authorize` is a navigation, not a fetch.
- **Responses.** Token responses carry `Cache-Control: no-store`. Errors are RFC 6749 JSON (`error`, `error_description`) and never echo inputs.
- **Bearer layer.** Answers 401 with `WWW-Authenticate: Bearer resource_metadata="…", scope="…"` (and `error="invalid_token"` when a token was sent). A token in the query string is refused.

## Counters (FR-020)

**Decision**: behind `otel`: `mbr_authz.registrations{mode,outcome}`, `mbr_authz.authorizations{outcome}`, `mbr_authz.tokens{grant_type,outcome}`, `mbr_authz.revocations{source}`, `mbr_authz.reuse_detected{kind}`. The client ID appears in spans only, never as a label: metadata-document client IDs are arbitrary URLs, and labels must come from small fixed sets (as in `mbr-auth-axum`). The spec's FR-020 is updated to match.

## R13. Declaring a tool's scope (rmcp)

**Decision**: scopes travel in the tool's `_meta`, under the key `io.mbround18/scopes`, as an array of scope IDs. Public tools carry `io.mbround18/public: true`. Helpers build the value:
```rust
#[tool(description = "Write a lore entry", meta = mcp_scopes(["lore:write"]))]
#[tool(description = "Server version", meta = mcp_public())]
```
rmcp 3.16's `#[tool]` macro accepts `meta = <expr>` (checked in `rmcp-macros` 3.16.0), and `ToolRouter::list_all()` returns the tools with their `meta`. So the scope map is read from the router, with no second list to keep in step.

**Validation at mount**: a tool with neither key, or naming a scope missing from the catalogue, fails with `AuthzError::Config`, naming the tool and the scope.

**Rejected**: a separate `.tool("name", scopes)` map (it drifts from the code); a custom attribute macro (it would fork rmcp's macro).

## R14. Enforcing tool scopes

**Decision**: enforcement happens in two places, and both must pass.
1. **Inside the server.** `Scoped<S: ServerHandler>` wraps any rmcp server.
   - `list_tools` returns only the tools the caller's `GrantIdentity` allows.
   - `call_tool` refuses a disallowed tool with JSON-RPC error `-32003`, carrying `data: { "error": "insufficient_scope", "scopes": [...] }`, before delegating.
   - The caller is read with `identity_from_context`. A call with no `GrantIdentity` sees only public tools. That covers stdio, test harnesses, or a mount someone forgot to protect.
2. **At the HTTP layer, for step-up.** The bearer layer, built with the tool scope map, reads the JSON-RPC body (capped at the mount's body limit, 1 MiB by default). For each `tools/call` it looks up the tool's scopes. If any are missing, it answers 403 with `WWW-Authenticate: Bearer error="insufficient_scope", scope="<held ∪ needed>", resource_metadata="…"`. A batch is judged as a whole. The body is then handed on unchanged.

**Why both**: only the HTTP answer triggers a client's step-up (R1). The in-server check makes the rule hold on every transport (SC-008).

**Rejected**: only the HTTP check (stdio and direct calls would skip it); only the in-server check (clients can't step up from a JSON-RPC error).

## R15. Step-up and superseded grants

**Decision**: an authorisation request carries the scopes the client asks for. When the person already holds a grant for the same client and resource, `ConsentRequest` also carries `already_granted`, so the page can show only the new scopes.

On approval:
1. The new grant is created with the full approved set.
2. Then the old grant is ended with reason `superseded`.
If the person declines, the old grant is left as it was.

**Rejected**: widening the existing grant in place (it would break the rule that a grant's scopes never widen, which the refresh check relies on); keeping both grants (callers would hold two overlapping grants and revocation would be confusing).

## R16. Scope inclusion

**Decision**: `.scope("lore:write", "…").includes(["lore:read"])`. At `finish()` the catalogue computes the closure: each scope maps to the full set it grants. Loops are a `Config` error naming the cycle.

Every check (`GrantIdentity::has`, `require`, the tool filter, the route layer, the GraphQL guard) tests against the closure of the grant's scopes. Tokens and consent show only the scopes approved, not the closure.

**Rejected**: wildcards (`lore:*`) — they make the consent page say less than the grant gives; inclusion is explicit.

## R17. One-call mounting (autowiring)

**Decision**: feature `mcp` adds `McpApp`:
```rust
let app = McpApp::builder(&authz)
    .server("/mcp", MyServer::new)          // S: ServerHandler + ToolCatalog
    .server("/mcp/admin", AdminServer::new)
    .finish()?;                             // axum::Router
```
`ToolCatalog` is a one-method trait, `fn tools() -> Vec<Tool>`. The macro `mbr_auth_server::tool_catalog!(MyServer)` implements it as `Self::tool_router().list_all()`; rmcp's `#[tool_router]` generates that associated function.

`finish()` does the following:
- reads each server's tools and validates the scopes (R13);
- adds the tool scopes to the published `scopes_supported`;
- registers each path as a resource;
- builds an `mbr-mcp-http` `MountTable` with `Layers { auth: bearer with step-up, metadata: protected-resource route }`, wrapping every server in `Scoped`;
- merges the OAuth router.
The result merges into an `mbr-server` app like any router.

**Rejected**: reading tools from a running instance's `list_tools` (that needs a fake request context); requiring a hand-written scope list.

## R18. axum and tower

**Decision**: feature `axum` adds:
- **`GrantIdentity` as an extractor** (`FromRequestParts`). Without a verified caller it rejects with the 401 challenge.
- **`authz.bearer(resource)`**: a tower layer for any router. It verifies the caller and inserts `GrantIdentity`, refusing with 401 when no valid token is present.
- **`authz.require_scope("lore:write")`**: a tower layer for `route_layer`. It answers 403 `insufficient_scope` with the same challenge as MCP.
- **`authz.optional_bearer(resource)`**: like `bearer`, but lets anonymous callers through, for routes that serve both.

All three are `Clone + Send + Sync`, and their futures are `Send`, so they stack with `mbr-server`'s layers.

## R19. GraphQL

**Decision**: feature `graphql` (async-graphql, `mbr-graphql-axum`) adds:
- `GrantContext`, a `mbr_graphql_axum::RequestContext` that copies `GrantIdentity` from the request extensions into the operation's data.
- `ScopeGuard::new("lore:read")`, an `async_graphql::Guard`, used as `#[graphql(guard = "ScopeGuard::new(\"lore:read\")")]`. A refusal is a field error with `extensions.code = "INSUFFICIENT_SCOPE"` and `extensions.scopes`; other fields resolve.
- `scopes_in_sdl(sdl)`, which lists the scopes named by `ScopeGuard`s registered through `ScopeGuard::declare`, so a test can assert that every guard's scope is in the catalogue.

For spec 034: its `@mcp(scope:)` tools give a `Vec<Tool>` with the same `_meta` keys (R13). So `McpApp::server` validates and enforces them like hand-written tools, and the tool executor runs the operation with the caller's `GrantIdentity` in its data. The field guards apply too (FR-030).

**Rejected**: an async-graphql directive-based guard here (034 owns the directive; guards are the library's own mechanism).
