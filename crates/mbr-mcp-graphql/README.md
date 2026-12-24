# mbr-mcp-graphql

MCP tools generated from a GraphQL schema. Mark the query and mutation fields an assistant may
use with `@mcp(scope: "…")`. Each becomes a tool, with the field's description, an input schema
from its arguments and a default selection set. Each call runs the same operation as the API, so
the API's resolvers and guards apply unchanged.

```toml
[dependencies]
mbr-mcp-graphql = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["async-graphql"] }
```

```rust
use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use mbr_mcp_graphql::{GraphQlToolServer, McpSurface, SchemaExecutor, mcp};
use mbr_mcp_http::{HttpConfig, MountTable};

struct Query;
#[Object]
impl Query {
    /// Count the lore entries.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn lore_count(&self) -> i32 { 3 }
}

fn mcp_routes() -> Result<axum::Router, Box<dyn std::error::Error>> {
    let schema = Schema::new(Query, EmptyMutation, EmptySubscription);
    let tools = GraphQlToolServer::new(McpSurface::from_schema(&schema)?, SchemaExecutor::new(schema));
    let table = MountTable::new(HttpConfig::default().allow_unauthenticated()).add("/mcp", move || tools.clone())?;
    Ok(table.into_router()?)
}
```

## What is in the box

- `mcp`, the type directive (feature `async-graphql`), and `MCP_DIRECTIVE_SDL` for SDL written by hand.
- `McpSurface`: the tools, from SDL or a schema. Every bad mark is reported at once.
- `GraphQlToolServer`: an rmcp server for stdio or `mbr-mcp-http`, with a byte budget on output.
- Ports: `ToolExecutor` (`SchemaExecutor`, `FnExecutor`) and `ToolFilter` (`AllowAll`, `ScopeFilter`).
- `Classification`: a test that every root field is either a tool or listed as not exposed.
- `testkit::assert_tool_matches_request` (feature `testkit`): a tool returns what the API returns.

See [`llms.md`](llms.md) and [`docs/guides/mcp-graphql.md`](../../docs/guides/mcp-graphql.md).
