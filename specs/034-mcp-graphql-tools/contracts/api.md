# Contract: the `mbr-mcp-graphql` public API

Features: `default = []`. They are:
- `async-graphql`: the directive and `SchemaExecutor`;
- `auth-server`: the 033 adapter, which implies `async-graphql`;
- `otel`;
- `testkit`.

## Marking fields (feature `async-graphql`)

```rust
use mbr_mcp_graphql::mcp;   // the TypeDirective

#[Object]
impl Query {
    /// Search the lore desk.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn search_lore(&self, text: String, limit: Option<i32>) -> Vec<Entry> { … }
}

#[Object]
impl Mutation {
    /// Record a piece of lore.
    #[graphql(directive = mcp::apply("lore:write".into(), Some("a lore entry".into())))]
    async fn write_lore(&self, input: NewEntry) -> Entry { … }
}
```

`mbr_mcp_graphql::MCP_DIRECTIVE_SDL` is the directive definition, for SDL written by hand:

```graphql
directive @mcp(scope: String!, writes: String) on FIELD_DEFINITION
```

## Building the surface

```rust
let surface = McpSurface::from_schema(&schema)?;            // feature async-graphql
let surface = McpSurface::from_sdl(include_str!("schema.graphql"))?;
let surface = McpSurface::builder()
    .scalar("DateTime", json!({"type": "string", "format": "date-time"}))
    .max_input_depth(5)
    .from_sdl(sdl)?;

surface.tools()          // &[GraphQlTool]
surface.tool("search_lore")
surface.rmcp_tools()     // Vec<rmcp::model::Tool>, with the 033 scope _meta
```

`SurfaceError` is `#[non_exhaustive]`:
- `Parse(String)`
- `Invalid(Vec<Problem>)`

`Problem` (each `Display` names the field as `Type.field`):
- `MissingScope { field }`
- `Subscription { field }`
- `NotRoot { field }`
- `Upload { field, argument }`
- `DuplicateName { name, first, second }`
- `WritesOnQuery { field }`
- `UnknownType { field, type_name }`

## Serving

```rust
let server = GraphQlToolServer::new(surface, SchemaExecutor::new(schema.clone()))
    .filter(ScopeFilter::new(|parts| my_scopes(parts)))   // optional; default: all visible
    .max_bytes(20_000);                                    // optional
// rmcp ServerHandler + Clone: stdio, or mbr_mcp_http::MountTable::add("/mcp", move || server.clone())
```

- `list_tools` returns the visible tools.
- `call_tool` handles:
  - an unknown or hidden tool: `invalid_params` "unknown tool `x`" (hidden tools are
    indistinguishable from unknown ones);
  - bad arguments: `invalid_params` naming the argument;
  - otherwise it runs the executor and maps the result (data-model, ExecResult).

### Ports

```rust
pub trait ToolExecutor: Send + Sync + 'static {
    fn execute(&self, call: ToolCall<'_>) -> impl Future<Output = ExecResult> + Send;
}
pub trait ToolFilter: Send + Sync + 'static {
    fn allows(&self, parts: Option<&http::request::Parts>, tool: &GraphQlTool) -> bool;
}
```

Shipped implementations:
- `SchemaExecutor<Q, M, S>` (feature `async-graphql`), with `.request_context(impl
  mbr_graphql_axum::RequestContext)`;
- `FnExecutor`;
- `AllowAll`;
- `ScopeFilter`.

## Spec 033 (feature `auth-server`)

```rust
use mbr_mcp_graphql::auth::{GrantFilter, McpAppGraphQl as _};

let tools = GraphQlToolServer::new(surface, SchemaExecutor::new(schema).request_context(GrantContext))
    .filter(GrantFilter);                                  // standalone use; McpApp also filters
let app = McpApp::builder(&authz).graphql_tools("/mcp", tools).finish()?;
```

- `graphql_tools` calls the new `McpAppBuilder::server_with_tools(path, tools, factory)` in
  `mbr-auth-server`. Its scopes are validated by `ToolScopes::from_tools`, so a mark naming an
  undeclared scope fails `finish()`, the same as a hand-written tool.
- **`mbr-auth-server` addition:**
  `pub fn server_with_tools<S, F>(self, path: &str, tools: Vec<rmcp::model::Tool>, factory: F) -> Self`
  where `S: ServerHandler + Send + 'static` and `F: Fn() -> S + Send + Sync + 'static`.
  `server(path, factory)` becomes `server_with_tools(path, S::tools(), factory)`.

## Classification (for service tests)

```rust
#[test]
fn every_root_field_is_classified() {
    Classification::from_schema(&build_schema())
        .assert_classified(&["Query.health", "Mutation.uploadAvatar"]);
}
```

- `check(&self, not_exposed) -> Vec<Finding>` returns the findings without panicking.
- `assert_classified` panics with one line per finding.

## Testkit (feature `testkit`)

```rust
mbr_mcp_graphql::testkit::assert_tool_matches_request(&server, &schema, "search_lore", json!({"text": "dragon"})).await;
```

It runs the tool and the equivalent GraphQL request (the same document), and asserts their data
is equal (SC-003).

## Telemetry

| Span | Attributes |
|---|---|
| `mcp.graphql.call` | `mcp.tool.name`, `graphql.operation.type`, `outcome` (`ok`, `graphql_error`, `invalid_arguments`, `denied`), `result.bytes` |

Counters (feature `otel`): `mbr_mcp_graphql.calls{tool,outcome}` and
`mbr_mcp_graphql.denials{tool}`. No argument value, document variable or result is recorded.
