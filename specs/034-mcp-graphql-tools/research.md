# Research: mbr-mcp-graphql

Each entry gives the decision, why, and what was rejected. Sources checked: async-graphql
7.2.1 (`src/registry/export_sdl.rs`, `tests/type_directive.rs`), rmcp 3.16 (`model/tool.rs`),
`mbr-mcp-core` (`budget.rs`, `schema.rs`, `result.rs`), `mbr-mcp-testkit` (`assert.rs`) and
`mbr-auth-server` (033: `mcp/scopes.rs`, `mcp/app.rs`, `graphql.rs`).

## R1. Marking fields: an async-graphql type directive

**Decision.** The crate defines and re-exports the directive with a fixed shape:

```rust
#[TypeDirective(location = "FieldDefinition")]
pub fn mcp(scope: String, writes: Option<String>) {}
```

A service applies it as `#[graphql(directive = mcp::apply("lore:read".into(), None))]`.
`MCP_DIRECTIVE_SDL` holds the `directive @mcp(scope: String!, writes: String) on
FIELD_DEFINITION` text, for SDL written by hand.

**Why.** async-graphql 7 writes `directive_invocations` on fields into `Schema::sdl()`
(`export_sdl.rs` writes ` {directive.sdl()}` after each field). So the marks travel with the
schema, with no registry access and no second list to keep in step.

**Rejected.**
- A builder list of field names: it drifts, which is the problem the spec exists to solve.
- A custom `#[mcp]` attribute macro: a new proc-macro crate, for what async-graphql already does.

## R2. Reading the surface: parse SDL, not the runtime registry

**Decision.** `McpSurface::from_sdl(&str)` parses with
`async_graphql_parser::parse_schema`. `from_schema(&Schema)` calls `schema.sdl()` and then
`from_sdl`.

**Why.**
- The async-graphql registry isn't a stable public API.
- SDL parsing works the same for a schema built in-process, a checked-in `schema.graphql`, or
  one fetched remotely, which leaves room for a remote executor later.
- The parser is already a workspace dependency (the `mbr-graphql-axum` `contract` feature) and
  builds for wasm.

**Rejected.** Introspection queries: these are async, and need a running schema to build a
static description.

## R3. Tool names

**Decision.** The snake case of the field name (`searchLore` becomes `search_lore`), from a
local function that splits on case changes and digits. A query and a mutation that map to the
same name fail with `SurfaceError::DuplicateName { first, second }`. The `name` argument on the
mark is left for later, per the spec's assumption.

**Why.** MCP clients show tool names to models, and snake case is the convention in rmcp and in
the workspace's hand-written tools. `heck` is only in the lock file as a transitive dependency,
and ten lines don't justify a new direct one.

## R4. Input schemas

**Decision.** Build JSON Schema 2020-12 objects from argument types:

| GraphQL | JSON Schema |
|---|---|
| `Int` | `integer` |
| `Float` | `number` |
| `String`, `ID` | `string` |
| `Boolean` | `boolean` |
| enum | `string` with `enum` and per-value descriptions folded into the description |
| input object | `object` with `properties`, `required` for non-null fields, `additionalProperties: false` |
| list | `array` with `items` |
| non-null | listed in the parent's `required` |
| custom scalar | `string` with the scalar's description, unless a mapping is registered (`SurfaceBuilder::scalar("DateTime", json!({"type":"string","format":"date-time"}))`) |
| `@oneOf` input | `oneOf` of single-property objects |

- Defaults and descriptions are copied over.
- Input objects nest to depth 5. Beyond that, or on a type already on the current path, the
  input becomes `{"type":"object","description":"<Type> (nested too deep to describe)"}`, which
  keeps the schema finite.
- The result is passed through `mbr_mcp_core::schema::compact_value`, so it matches
  hand-written tools (FR-004).

**Rejected.** `$defs` with `$ref`: smaller, but several MCP clients flatten or reject `$ref` in
tool schemas. Inlining to a fixed depth is the safer common ground.

## R5. Default selection sets

**Decision.** For the field's return type, with lists and non-null unwrapped:
- **Scalar or enum**: no selection.
- **Object**: its scalar and enum fields, plus one level of object fields with their own scalar
  and enum fields. Fields with a required argument are skipped at both levels.
- **Interface**: `__typename`, plus the interface's own fields under the same rules.
- **Union**: `__typename` only, since union members share no fields.
- **Empty**: if the selection would be empty, use `__typename`, and append "(returns only the
  type name)" to the tool's description.

The selection is built once, at surface time, and stored as text.

**Why.** This is the spec's rule (US2.2), and it is deterministic. Fields keep their SDL order,
so snapshots are stable.

## R6. Running a call: build a document with variables

**Decision.** For tool `t`, the operation is `query|mutation Tool($a: T!, …) { field(a: $a, …)
{ <selection> } }`.
- Only the variables the caller supplied are declared, so GraphQL defaults still apply.
- The arguments are sent as variables, never spliced into the text.
- Before building, a light check runs: unknown argument names are refused, required arguments
  must be present, and a top-level JSON type must match a scalar or enum. Failures give
  `CallError::InvalidArgument { name, reason }`, which becomes rmcp `invalid_params`.
- Deeper type coercion is GraphQL's variable validation, which also runs before any resolver.

So nothing runs on bad input (US2.5), with no JSON Schema validator dependency.

**Rejected.** The `jsonschema` crate: a large new dependency to repeat what GraphQL's variable
coercion already guarantees.

## R7. Executor port and the in-process executor

**Decision.**

```rust
pub trait ToolExecutor: Send + Sync + 'static {
    fn execute(&self, call: ToolCall<'_>) -> impl Future<Output = ExecResult> + Send;
}
```

- `ToolCall` holds the tool, the document, the variables and the caller's request `Parts` (from
  rmcp's `RequestContext` extensions, as `mbr_mcp_http::identity_from_context` reads them).
- `ExecResult` is `{ data: Option<Value>, errors: Vec<GraphQlError> }`.
- `SchemaExecutor::new(schema)` runs `schema.execute(Request::new(doc).variables(..))`.
  `.request_context(impl mbr_graphql_axum::RequestContext)` adds request data exactly as the
  service's `/graphql` route does. With 033's `GrantContext`, resolvers and `ScopeGuard` see the
  same `GrantIdentity` either way.
- `FnExecutor` (a closure) is for tests.

**Why.** It reuses the context hook the GraphQL route already has, so guards and loaders behave
identically. That is the basis of SC-003.

## R8. Visibility: the filter port, and the 033 integration

**Decision.**
- `ToolFilter::allows(&self, parts: Option<&Parts>, tool: &GraphQlTool) -> bool`. With no
  filter, everything is visible.
- `ScopeFilter::new(|parts| -> Option<HashSet<String>>)` takes a closure for any auth scheme.
- Feature `auth-server`:
  - `GrantFilter` reads `GrantIdentity` from the extensions and uses `has(scope)`, so inclusion
    applies.
  - `McpAppGraphQl::graphql_tools(builder, path, server)` mounts through 033's `McpApp`. The
    tools carry `io.mbround18/scopes` `_meta` (`mbr_auth_server::mcp::mcp_scopes`), so
    `McpApp`'s `Scoped` and its HTTP step-up apply unchanged.
- `mbr-auth-server` gains `McpAppBuilder::server_with_tools(path, tools: Vec<Tool>, factory)`,
  because `ToolCatalog::tools()` is static and a surface is built at run time.

`GraphQlToolServer` checks its own filter on both list and call, so it is safe standalone
(US3.2). Under `McpApp` both layers agree, because they read the same scopes.

**Rejected.** Filtering only inside `GraphQlToolServer` under `McpApp`: clients would get
`-32003`, not the `403` that triggers re-authentication.

## R9. Output

**Decision.**
- The tool result's text is the compact JSON of `data.<field>`.
- When it exceeds the budget (default 20,000 bytes, set by `GraphQlToolServer::max_bytes`): a
  list result keeps leading items while they fit, and the `Budget::footer()` line is appended.
  A non-list result over the budget is replaced by a notice with the footer.
- `structuredContent` carries the same value when it fits.
- GraphQL errors become `CallToolResult` with `is_error: true` and the messages, without paths
  to arguments' values (FR-008). If data is partial, it comes first and the errors follow.
- A malformed call (unknown tool, bad arguments) is a protocol error.

## R10. Snapshot testing

**Decision.** Use `mbr_mcp_testkit::assert_tool_list_matches_snapshot(&tools, path)`, which
exists already. The spec assumed a new variant would be needed; it isn't. `MBR_UPDATE_SNAPSHOTS=1`
re-blesses.

## R11. Classification helpers

**Decision.**
- `Classification::from_sdl(&str)` (and `from_schema`) gives `assert_classified(not_exposed:
  &[&str])`. It panics listing every root query or mutation field that is neither marked nor in
  `not_exposed`, every marked subscription, and every marked field with an `Upload` argument
  (at any depth of input objects). Names are written `Query.field` and `Mutation.field`.
- A `Result` form, `check(..) -> Vec<Finding>`, serves custom reporting.
- Surface building enforces the subscription and upload rules too (FR-011), so a mistake can't
  reach run time even without the test.

## R12. Telemetry

**Decision.**
- One span per call, `mcp.graphql.call`, with:
  - `mcp.tool.name`;
  - `graphql.operation.type` (query or mutation);
  - `outcome` (ok, graphql_error, invalid_arguments, denied);
  - `result.bytes`.

  The duration comes from the span.
- Feature `otel` adds the counters `mbr_mcp_graphql.calls{tool,outcome}` and
  `mbr_mcp_graphql.denials{tool}`.
- Tool names come from the schema, so the label set is fixed at start-up.
- No variables, documents or results are recorded. `tests/no_values.rs` asserts this with
  `capture_spans`.

## R13. Ordering with 033

033 is PR #52; its merge is pending at planning time. The core of this crate, with `ScopeFilter`,
doesn't depend on it. Feature `auth-server` and `server_with_tools` wait until #52 is on `main`; how this branch picks up that `main` is the owner's call.
