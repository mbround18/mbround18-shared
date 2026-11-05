# Contract: HTTP transport (`mbr-mcp-http`)

## Defaults (hardened)

| Setting | Default | Opt-in to relax |
|---|---|---|
| `allowed_hosts` | rmcp default: `localhost`, `127.0.0.1`, `::1` | `HttpConfig::allowed_hosts(["mcp.example.com", "mcp.example.com:443"])` — behind a reverse proxy list the external `Host`. |
| `allowed_origins` | none (non-browser clients) | `allowed_origins([...])` |
| `body_limit` | `Some(1 MiB)` | `body_limit(None)` disables |
| Auth | **required**: `into_router()` returns `Error::AuthRequired` if `Layers.auth` is `None` | `HttpConfig::allow_unauthenticated()` (logged at `warn!` once at build) |
| Bind address | not this crate's concern; 002 `ListenArgs` (example passes `--host 127.0.0.1`) | |

## `MountTable`

| Call | Behaviour |
|---|---|
| `MountTable::new(config)` | Empty table. |
| `.add(path, factory)` | `path` must start with `/`, no whitespace, no trailing `/` (normalised: `/mcp/a/` → `/mcp/a`). Duplicate (after normalisation) → `Err(Error::DuplicatePath(path))` **before any bind**. Returns `Result<Self>` so chains use `?`. |
| `.layers(Layers)` | Replaces the layer set. |
| `.into_router()` | `Error::Empty` when no mounts; `Error::AuthRequired` per above; otherwise for each path builds `StreamableHttpService::new(factory, LocalSessionManager::default().into(), StreamableHttpServerConfig::default().with_allowed_hosts(..).with_allowed_origins(..))`, nests it at `path`, wraps **that sub-router only** in: body limit → auth → (health at `<path>/healthz` if given) → (metadata at `<path>/.well-known/oauth-protected-resource` if given), then merges all into one `axum::Router`. The adopter `merge`s it into the 005 app; 005's `/healthz`, `/readyz` are untouched (test asserts). |

## `Layers`

| Field | Type | Applied to |
|---|---|---|
| `auth` | `Option<AuthLayer>` | every mounted path |
| `health` | `Option<Router>` | nested at `<path>/healthz` (for MCP-only deployments without 005 health) |
| `metadata` | `Option<MethodRouter>` | `<path>/.well-known/oauth-protected-resource` (audit-mcp's resource-server metadata; OAuth flow is 006's) |
| `body_limit` | `Option<usize>` | overrides `HttpConfig.body_limit` for the MCP routes |

`layers::bearer_auth(expected: SecretString) -> AuthLayer`: parses `Authorization: Bearer <token>`; compares with `subtle::ConstantTimeEq` on bytes of equal length (length mismatch is also constant-time-ish by comparing against a same-length pad); failure → `401` with `WWW-Authenticate: Bearer realm="mcp"`, empty body; never logs the token. Success inserts `BearerToken(SecretString)` into request extensions for `BearerFromRequest`.

## Request context helpers

| Fn | Behaviour |
|---|---|
| `bearer_from_parts(&Parts) -> Option<SecretString>` | Reads `Authorization` header, case-insensitive `Bearer ` scheme, trims; `None` when absent/malformed. |
| `identity_from_context::<T>(&RequestContext<RoleServer>) -> Option<T>` | `ctx.extensions.get::<http::request::Parts>()` → `.extensions.get::<T>().cloned()`; `None` over stdio. Works with 006's `Identity` or any `Clone + Send + Sync + 'static`. |
| `Tokens::token(&self, ctx)` | `FixedToken(s)` → `Some(s.clone())` always (stdio); `BearerFromRequest` → `identity_from_context::<BearerToken>` or `bearer_from_parts` on the stored `Parts`. |

## Tests (`mbr-testkit-http::oneshot`, no sockets)

- Two mounts `/mcp/a`, `/mcp/b`: `POST /mcp/a` `initialize` with valid bearer → 200 with `serverInfo.name` of A; `/mcp/b` → B.
- Third `.add("/mcp/a", ..)` → `Err(DuplicatePath("/mcp/a"))`.
- No bearer → 401 + `WWW-Authenticate`; wrong bearer → 401; `allow_unauthenticated()` + no `auth` layer → 200.
- `Host: evil.example` with default config → rmcp rejects (4xx); with `allowed_hosts(["evil.example"])` → 200.
- App router `GET /healthz` (005) → 200 regardless of MCP auth.
- Tool `whoami` returns `identity_from_context::<TestIdentity>` after a test layer inserts it.
