## Purpose
MCP tools generated from a GraphQL schema (spec 034). Mark query and mutation fields with `#[graphql(directive = mcp::apply("lore:read".into(), None))]` (or `@mcp(scope: "lore:read", writes: "…")` in SDL; `MCP_DIRECTIVE_SDL` is the definition). `McpSurface::from_schema(&schema)?` (or `from_sdl`, or `McpSurface::builder().scalar("DateTime", json!({...})).max_input_depth(5).from_sdl(..)`) builds one `GraphQlTool` per marked field: `name` (snake case), `description` (the field's, plus `Writes: …`), `input_schema` (JSON Schema from the arguments, compacted; recursive inputs stop at the depth), `selection` (scalars and enums, one level of object fields, never a field that needs an argument; interfaces add `__typename`; unions select only `__typename`), `scope`, `operation`. `to_rmcp()` adds `readOnlyHint` on queries and `_meta` `io.mbround18/scopes`. `GraphQlToolServer::new(surface, executor)` is an rmcp `ServerHandler` + `Clone`: `.filter(ToolFilter)`, `.max_bytes(n)` (default 20,000), `.call(name, &args, parts)` for direct use. A call checks arguments (unknown, missing, null, wrong JSON type → `invalid_params` naming the argument, before anything runs), builds `query Name($a: T) { field(a: $a) { … } }` with the arguments as variables, runs it through the `ToolExecutor` port and returns `data[field]` as JSON text, cut to the budget with `Budget`'s footer, plus `structured_content` for an object that fits. GraphQL errors give `is_error: true`. `Classification::from_schema(&schema).assert_classified(&["Query.health"])` keeps every root field either marked or listed as not exposed.

## When not to use
- Do not mark subscriptions, fields of non-root types or fields taking `Upload`: the surface refuses them (`SurfaceError::Invalid` lists every problem).
- Do not serve with the default `AllowAll` filter on a network without your own authentication; use `ScopeFilter` or spec 033's `McpApp`.
- Do not use it for a raw "run any GraphQL" tool: tools exist only for marked fields, with fixed selections. Write a hand-made rmcp tool when a caller needs a custom selection.
- Do not log arguments or results around it: the crate records only the tool name, operation type, outcome and byte count.

## Features
`default = []`. `async-graphql`: the `mcp` type directive, `McpSurface::from_schema`, `Classification::from_schema` and `SchemaExecutor<Q, M, S>` (`.request_context(impl mbr_graphql_axum::RequestContext)` adds request data, such as 033's `GrantContext`, the way the `/graphql` route does). `auth-server`: `auth::GrantFilter` (the caller's `GrantIdentity` covers the tool's scope, inclusion applies) and `auth::McpAppGraphQl` (`McpApp::builder(&authz).graphql_tools("/mcp", tools).finish()?`, which validates the marks' scopes against the catalogue and adds bearer, step-up and per-tool scopes; pair with `SchemaExecutor::request_context(GrantContext)`). `otel`: counters `mbr_mcp_graphql.calls{tool,outcome}` and `mbr_mcp_graphql.denials{tool}`. `testkit` (implies `async-graphql`): `testkit::assert_tool_matches_request(&server, &schema, "tool", json!({...})).await`. Always on: `McpSurface`, `SurfaceBuilder`, `GraphQlTool`, `ArgSpec`, `Shape`, `Operation`, `GraphQlToolServer`, `DEFAULT_MAX_BYTES`, `ToolExecutor`, `ToolCall`, `ExecResult`, `GraphQlError`, `FnExecutor`, `ToolFilter`, `AllowAll`, `ScopeFilter`, `Classification`, `Finding`, `SurfaceError`, `Problem`, `CallError`, `SCOPES_META_KEY`.

## Environment
The crate reads no environment variables.

## Wiring example
```rust
use mbr_mcp_graphql::{GraphQlToolServer, McpSurface, ScopeFilter, SchemaExecutor, mcp};

// In the schema: #[graphql(directive = mcp::apply("lore:write".into(), Some("a lore entry".into())))]
let surface = McpSurface::from_schema(&schema)?;
let tools = GraphQlToolServer::new(surface, SchemaExecutor::new(schema.clone()).request_context(MyContext))
    .filter(ScopeFilter::new(|parts| scopes_of(parts)))   // Option<HashSet<String>>; None hides everything
    .max_bytes(20_000);
let mcp = mbr_mcp_http::MountTable::new(HttpConfig::default())
    .add("/mcp", move || tools.clone())?
    .layers(Layers { auth: Some(auth), ..Layers::default() })
    .into_router()?;
// Over stdio: mbr_mcp_core::bootstrap::serve_stdio(tools) (no Parts, so ScopeFilter shows nothing).
```

## Test adapter
`McpSurface::from_sdl` takes hand-written SDL (prepend `MCP_DIRECTIVE_SDL`). Snapshot the tool list with `mbr_mcp_testkit::assert_tool_list_matches_snapshot(&surface.rmcp_tools(), path)` (`MBR_UPDATE_SNAPSHOTS=1` re-blesses). `FnExecutor(|call: ToolCall<'_>| ExecResult { .. })` fakes the API and records `call.document` / `call.variables`. `server.call(name, &args, Some(&parts))` exercises filters with a hand-made `http::request::Parts`; `mbr_mcp_testkit::duplex_client(server)` drives it over MCP in-process. Feature `testkit`: `assert_tool_matches_request` proves a tool returns what the same GraphQL request returns. Add a `Classification` test to the service so new root fields must be classified.
