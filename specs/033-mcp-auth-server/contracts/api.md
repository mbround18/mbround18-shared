# Contract: mbr-auth-server

## Rust API (core)

```rust
let server = AuthorizationServer::builder(issuer: Url, resource: Url)   // https off loopback, else Err(Config)
    .resource(another: Url)                       // optional further resources
    .scope("lore:read", "Read your lore")         // id, plain words; .default_scope(..) marks defaults
    .scope("lore:write", "Change your lore").includes(["lore:read"])   // inclusion (R16)
    .registration(Registration::Both)             // Dynamic | MetadataDocuments | Both | None
    .consent(Arc<dyn Consent>)
    .store(Arc<dyn GrantStore>)
    .clock(Arc<dyn Clock>).random(Arc<dyn RandomSource>)   // defaults: system
    .access_ttl(Duration).code_ttl(..).request_ttl(..)
    .idle_limit(Duration).max_lifetime(Option<Duration>)
    .base_path("/oauth")
    .finish()?;                                   // Result<AuthorizationServer, AuthzError>
```

| Method | Returns | Notes |
|---|---|---|
| `register(ClientRegistration)` | `Client` | RFC 7591 rules (R7). |
| `authorize(AuthorizeParams)` | `AuthorizeOutcome::{Consent(Url), RedirectError(Url), ShowError(AuthorizeError)}` | `ShowError` when the redirect can't be trusted. |
| `decide(request_id, Decision)` | `Url` to redirect the person to | `Decision::{Approve { subject, scopes, extra }, Deny}`. |
| `exchange_code(CodeExchange)` | `TokenResponse` | Checks client, redirect, resource, PKCE; reuse ends the grant. |
| `refresh(RefreshRequest)` | `TokenResponse` | Rotation, narrowing, reuse ends the grant. |
| `revoke_token(&SecretString)` | `()` | RFC 7009: same answer for unknown tokens. |
| `revoke_grant(grant_id)` | `()` | Service side; clears this process's cache entry. |
| `grants_for(subject)` | `Vec<GrantSummary>` | Client name, scopes, created, last used. |
| `verify(&SecretString, resource)` | `GrantIdentity` | Store read or 2 s cache; idle check; touches `last_used_at` hourly. |
| `sweep()` | `SweepReport` | Expired requests, codes, access tokens; idle grants; unused clients. |
| `metadata()` / `protected_resource_metadata(resource)` | `serde_json::Value` | RFC 8414 / RFC 9728 documents. |

`TokenResponse { access_token: SecretString, token_type: "Bearer", expires_in, refresh_token: SecretString, scope }`; `Debug` redacts.

### Ports

```rust
pub trait Consent: Send + Sync {
    fn start(&self, request: &ConsentRequest) -> Url;            // id, client name and host, scopes + text, resource
    fn error_page(&self, _error: &AuthorizeError) -> Option<Url> { None }
}

pub trait GrantStore: Send + Sync {          // native async fn, Send futures
    async fn put_client(&self, client: Client) -> Result<()>;
    async fn client(&self, id: &str) -> Result<Option<Client>>;
    async fn put_request(&self, request: AuthorizationRequest) -> Result<()>;
    async fn take_request(&self, id: &str) -> Result<Option<AuthorizationRequest>>;   // atomic, once
    async fn create_grant(&self, grant: Grant, code: Code) -> Result<()>;
    async fn take_code(&self, hash: &TokenHash) -> Result<CodeTake>;   // Fresh(Code) | Consumed { grant_id } | Unknown
    async fn issue(&self, grant_id: &str, access: TokenRecord, refresh: TokenRecord) -> Result<()>;
    async fn rotate_refresh(&self, old: &TokenHash, access: TokenRecord, refresh: TokenRecord, scopes: Option<ScopeSet>) -> Result<Rotation>;   // Rotated(Grant) | Reused { grant_id } | Unknown
    async fn access(&self, hash: &TokenHash) -> Result<Option<(TokenRecord, Grant)>>;
    async fn find_grant_by_token(&self, hash: &TokenHash) -> Result<Option<String>>;
    async fn end_grant(&self, grant_id: &str, reason: EndReason, at: Timestamp) -> Result<()>;
    async fn touch_grant(&self, grant_id: &str, at: Timestamp) -> Result<()>;
    async fn grants_for(&self, subject: &str) -> Result<Vec<GrantSummary>>;
    async fn sweep(&self, now: Timestamp, policy: &SweepPolicy) -> Result<SweepReport>;
}
```

The builder takes any `GrantStore` and boxes it internally (an object-safe wrapper that is not public). `MemGrantStore` (feature `mem`) and `PgGrantStore` (`mbr-auth-store-postgres`, feature `server`) implement it; both run `mbr_auth_testkit::grant_store_conformance!`.

### Errors

`AuthzError` is `#[non_exhaustive]`. Its `code()` values are:
- `invalid_request`
- `invalid_client`
- `invalid_grant`
- `unauthorized_client`
- `unsupported_grant_type`
- `invalid_scope`
- `invalid_target`
- `access_denied`
- `invalid_redirect_uri`
- `invalid_client_metadata`
- `invalid_token`
- `insufficient_scope`
- `config`
- `store`
- `fetch`

The HTTP layer maps them to the standard responses: `config` and `store` become `server_error`, and `fetch` becomes `invalid_client`. No variant carries a secret or an input value. A grant ended by step-up records `EndReason::Superseded`; its tokens then get `invalid_token`, so there is no `superseded` error code.

## Feature `axum`

```rust
let router: axum::Router = server.router();                 // endpoints below
let auth   = server.bearer_layer(resource);                 // mbr_mcp_http::AuthLayer
let meta   = server.protected_resource_route(resource);     // MethodRouter for Layers.metadata
// in a tool:
let who = mbr_mcp_http::identity_from_context::<GrantIdentity>(&ctx)?;
who.require("lore:write")?;                                 // Err → 403 insufficient_scope
```

| Endpoint | Method | Body | Success | Errors |
|---|---|---|---|---|
| `/.well-known/oauth-authorization-server[/<issuer path>]` | GET | | RFC 8414 JSON | |
| `/.well-known/openid-configuration[/<issuer path>]` | GET | | same document | |
| `/.well-known/oauth-protected-resource/<resource path>` | GET | | RFC 9728 JSON | 404 for unknown resource |
| `<base>/register` | POST | JSON (RFC 7591) | 201 client information | 400 `invalid_redirect_uri`, `invalid_client_metadata` |
| `<base>/authorize` | GET | query | 302 to the consent page | 302 to client with `error` (trusted redirect), else error page or 400 text |
| `<base>/token` | POST | form | 200 JSON, `Cache-Control: no-store` | 400/401 RFC 6749 JSON |
| `<base>/revoke` | POST | form | 200 (also for unknown tokens) | 400 `invalid_request` |

Metadata fields published:
- `issuer`
- `authorization_endpoint`
- `token_endpoint`
- `registration_endpoint` (when dynamic registration is on)
- `revocation_endpoint`
- `scopes_supported`
- `response_types_supported: ["code"]`
- `grant_types_supported: ["authorization_code", "refresh_token"]`
- `code_challenge_methods_supported: ["S256"]`
- `token_endpoint_auth_methods_supported: ["none"]`
- `revocation_endpoint_auth_methods_supported: ["none"]`
- `client_id_metadata_document_supported` (when on)

Bearer layer answers:
- No token: 401 with `WWW-Authenticate: Bearer resource_metadata="<url>", scope="<defaults>"`.
- Bad, expired, revoked or wrong-resource token: 401 with `error="invalid_token"` added.
- Token in the query string: 400.

## Feature `axum`: any route (R18)

```rust
async fn handler(who: GrantIdentity) -> impl IntoResponse { … }      // 401 challenge if absent
let api = Router::new()
    .route("/api/lore", post(write_lore))
    .route_layer(authz.require_scope("lore:write"))                   // 403 insufficient_scope
    .layer(authz.bearer(resource));                                   // or optional_bearer
```

`GrantIdentity::has(scope) -> bool` and `require(scope) -> Result<(), AuthzError>` both apply inclusion.

## Feature `mcp`: rmcp (R13, R14, R17)

```rust
#[tool_router]
impl Lore {
    #[tool(description = "Search lore", meta = mcp_scopes(["lore:read"]))]
    async fn search(&self, ..) -> Result<CallToolResult, McpError> { … }
    #[tool(description = "Write lore", meta = mcp_scopes(["lore:write"]))]
    async fn write(&self, ctx: RequestContext<RoleServer>, ..) -> … {
        let who = identity_from_context::<GrantIdentity>(&ctx);       // subject, scopes, extra
        …
    }
    #[tool(description = "Version", meta = mcp_public())]
    async fn version(&self) -> … { … }
}
tool_catalog!(Lore);                       // impl ToolCatalog via Self::tool_router().list_all()

let app: Router = McpApp::builder(&authz)
    .server("/mcp", Lore::new)
    .finish()?;                            // OAuth routes + metadata + bearer with step-up + Scoped<Lore>
```

| Item | Behaviour |
|---|---|
| `mcp_scopes([..])`, `mcp_public()` | `Meta` values with keys `io.mbround18/scopes` / `io.mbround18/public`. |
| `ToolScopes::from_tools(&[Tool], &ScopeCatalog)` | Validates per data-model.md; `Err(Config)` names the tool. |
| `Scoped::new(server, ToolScopes)` | `ServerHandler`; `list_tools` filtered by the caller's closure; `call_tool` refused with JSON-RPC `-32003` and `data.error = "insufficient_scope"`, `data.scopes`. No identity → public tools only. |
| Step-up check (in `bearer` when built with `ToolScopes`) | `tools/call` (or a batch) needing a missing scope → 403, `WWW-Authenticate: Bearer error="insufficient_scope", scope="<held ∪ needed>", resource_metadata="…"`; the body is passed on unchanged otherwise; body capped at the mount's limit. |
| `McpApp::builder(&authz).server(path, factory).body_limit(..).finish()` | Registers each path as a resource, adds tool scopes to `scopes_supported`, mounts with `mbr-mcp-http`, merges the OAuth router. |
| `ConsentRequest.already_granted` | Set on step-up; approval ends the previous grant as `superseded` (R15). |

## Feature `graphql` (R19)

```rust
let gql = GraphqlApp::builder(schema).request_context(GrantContext).finish();
#[Object] impl Query {
    #[graphql(guard = "ScopeGuard::new(\"lore:read\")")]
    async fn lore(&self, ctx: &Context<'_>) -> Result<Vec<Lore>> {
        let who = ctx.data::<GrantIdentity>()?; …
    }
}
```

A refusal is a field error, `extensions.code = "INSUFFICIENT_SCOPE"`, `extensions.scopes = [...]`. `ScopeGuard::declared()` lists every guard's scope for a test against the catalogue.

## Spans and counters

| Span | Attributes |
|---|---|
| `authz.register` | `mode`, `outcome` |
| `authz.authorize` | `client_id`, `outcome` |
| `authz.decide` | `client_id`, `outcome` |
| `authz.token` | `grant_type`, `client_id`, `outcome` |
| `authz.revoke` | `source`, `outcome` |
| `authz.verify` | `cached`, `outcome` |
| `authz.scope_check` | `surface` (`mcp_http`, `mcp_server`, `route`, `graphql`), `outcome` (never the scope list of the caller) |

Counters (feature `otel`): `mbr_authz.registrations`, `mbr_authz.authorizations`, `mbr_authz.tokens`, `mbr_authz.revocations`, `mbr_authz.reuse_detected`, `mbr_authz.scope_denials{surface}`, with labels from fixed sets only (research, Counters).
