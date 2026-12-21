# MCP tools from a GraphQL schema

A service with a GraphQL API already describes its operations: names, arguments, types and
descriptions. `mbr-mcp-graphql` turns the fields you mark into MCP tools, so an assistant gets the
same operations as the API with no second surface to maintain. Every call runs through the API's
own resolvers and guards.

```toml
mbr-mcp-graphql = { git = "https://github.com/mbround18/mbround18-shared", tag = "vX.Y.Z", features = ["async-graphql"] }
```

## Marking fields

Mark a query or mutation field with the `mcp` directive. `scope` is required; `writes` says what
a mutation changes, and appears in the tool's description.

```rust
use mbr_mcp_graphql::mcp;

#[Object]
impl Query {
    /// Search lore entries by title.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn search_lore(&self, text: String, #[graphql(default = 10)] limit: i32) -> Vec<Entry> { … }
}

#[Object]
impl Mutation {
    /// Add a lore entry.
    #[graphql(directive = mcp::apply("lore:write".into(), Some("a lore entry".into())))]
    async fn write_lore(&self, entry: NewEntry) -> Entry { … }
}
```

In SDL written by hand, prepend `MCP_DIRECTIVE_SDL` and write
`searchLore(text: String!): [Entry!]! @mcp(scope: "lore:read")`.

What to expose is a decision per field. A good tool is something an assistant would ask for
in one step: a search, a lookup, a small write. Leave out liveness checks, bulk exports,
uploads and anything whose arguments only a UI can produce. Subscriptions are never tools.

`McpSurface::from_schema(&schema)?` builds the tools. It refuses a bad mark and lists every
problem at once, each with its `Type.field`:
- a missing or malformed scope (`[a-z0-9:_.-]`, 1 to 64 characters);
- a subscription, or a field that is not on the query or mutation type;
- an `Upload` argument, even inside an input object;
- two fields with the same tool name;
- `writes` on a query, or over 200 characters;
- an unknown type.

## Input schemas and custom scalars

Each argument becomes a property:
- `Int` → integer, `Float` → number, `String` and `ID` → string, `Boolean` → boolean;
- enums → string with an `enum` list, and the value descriptions;
- lists → array;
- input objects → nested objects (`@oneOf` becomes `oneOf`);
- non-null arguments without a default → `required`;
- defaults → `default`;
- descriptions carry over.

Input objects are described five levels deep; a recursive input stops there with a short
description instead of looping (`.max_input_depth(n)` changes it).

Custom scalars are strings with the scalar's description. Give a better schema with the builder:

```rust
let surface = McpSurface::builder()
    .scalar("DateTime", json!({ "type": "string", "format": "date-time" }))
    .from_sdl(&schema.sdl())?;
```

Adding an argument to a marked field changes its tool's input schema with no other code change.

## Default selections and their limits

A tool selects for its caller:
- scalars and enums of the result type;
- one level of nested objects (their scalars and enums);
- `__typename` for interfaces;
- only `__typename` for unions.

Fields that need an argument are skipped. A type with nothing selectable returns only its type
name, and the tool's description says so. If an assistant needs deeper data, expose a
dedicated field that returns it, or write that tool by hand.

## Calls and output budgets

A call checks its arguments first. An unknown, missing, null or mistyped argument is refused
with `invalid_params` naming it, and nothing runs. Then the call becomes one GraphQL operation,
with the arguments passed as variables, never pasted into the text. The result is the field's
data as JSON:
- lists keep their leading items while they fit the byte budget (default 20,000,
  `.max_bytes(n)`), then a footer says how many were skipped;
- an object over the budget becomes a short notice;
- an object that fits is also returned as `structured_content`;
- GraphQL errors return `is_error: true` with the messages, after any partial data.

## Filters and sign-in

`ToolFilter` decides per caller which tools are visible; a hidden tool answers exactly like an
unknown one. The default, `AllowAll`, is for servers behind your own authentication.
`ScopeFilter::new(|parts| …)` reads the caller's scopes from the HTTP request and shows the
tools whose scope they hold. Over stdio there is no request, so it shows nothing.

To run the API's guards on tool calls, pass the request context the `/graphql` route uses:
`SchemaExecutor::new(schema).request_context(MyContext)`.

With spec 033's `mbr-auth-server`, each tool's scope is in `_meta` `io.mbround18/scopes`, the key
`McpApp` reads, so sign-in, per-tool scopes and step-up apply to generated tools as they do to
hand-written ones. With feature `auth-server`, mount the tools in one call:

```rust
use mbr_mcp_graphql::auth::McpAppGraphQl as _;

let tools = GraphQlToolServer::new(surface, SchemaExecutor::new(schema).request_context(GrantContext));
let app = McpApp::builder(&authz).graphql_tools("/mcp", tools).finish()?;
```

`finish()` fails, naming the tool, if a mark names a scope the authorisation server doesn't
declare. `GrantContext` gives resolvers and `ScopeGuard`s the same caller as the tool call.
Outside `McpApp`, `auth::GrantFilter` filters by the caller's grant, with scope inclusion.

## The classification test

Add one test to the service, so every new root field is a decision:

```rust
#[test]
fn every_root_field_is_classified() {
    Classification::from_schema(&build_schema())
        .assert_classified(&["Query.health", "Mutation.uploadAvatar"]);
}
```

It fails, one line per problem, when a field is neither marked nor listed, a subscription or
`Upload` field is marked, a listed field is also marked, or the list names a field that no
longer exists. `check` returns the same findings without panicking.

For the tools themselves, `testkit::assert_tool_matches_request(&server, &schema, "search_lore",
json!({"text": "dragon"})).await` (feature `testkit`) proves a tool returns what the same GraphQL
request returns.

## Moving from `crates/thunderforge-mcp`

ThunderForge's stopgap (`TODO(shared): mcp-tools-from-graphql`) has the same directive signature,
so marks stay as they are.
1. Swap the dependency for `mbr-mcp-graphql`, with the `async-graphql` feature.
2. Import `mcp` from it.
3. In `apps/thunderforge/src/mcp_mount.rs`, build
   `GraphQlToolServer::new(McpSurface::from_schema(&schema)?, SchemaExecutor::new(schema).request_context(..))`
   and mount it with `mbr-mcp-http`.
4. Replace the local filter with 033's `McpApp` (`graphql_tools`, feature `auth-server`), or
   with `ScopeFilter`.
5. Keep the classification test, now `Classification::assert_classified`.
6. Delete the stopgap crate.
