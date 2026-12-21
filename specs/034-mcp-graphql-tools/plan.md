# Implementation Plan: mbr-mcp-graphql, MCP tools generated from a GraphQL schema

**Branch**: `034-mcp-graphql-tools` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/034-mcp-graphql-tools/spec.md`

## Summary

A new crate, `mbr-mcp-graphql`, turns marked GraphQL root fields into MCP tools.

**Declaring tools.**
- A service marks fields with the re-exported async-graphql type directive:
  `#[graphql(directive = mcp::apply("lore:read".into(), None))]`.
- `McpSurface::from_sdl` (or `from_schema`, which reads `schema.sdl()`) parses the SDL with
  `async-graphql-parser`.
- From each marked field it builds one `GraphQlTool`:
  - a snake-case name and the field's description;
  - an input schema from the arguments, compacted like `mbr-mcp-core`'s tools;
  - a default selection set;
  - annotations: read-only for queries, plus the `writes` note for mutations;
  - the scope, carried in 033's `io.mbround18/scopes` `_meta` key.

**Serving them.**
- `GraphQlToolServer` is an rmcp `ServerHandler`. It lists and calls tools through two ports:
  - `ToolExecutor`, with `SchemaExecutor` for an in-process async-graphql schema. It reuses
    `mbr-graphql-axum`'s `RequestContext`, so 033's `GrantContext` passes the caller straight
    through.
  - `ToolFilter`, for per-caller visibility. Feature `auth-server` adds `GrantFilter` over 033's
    `GrantIdentity`.
- Results are cut to an `mbr-mcp-core` `Budget` with the standard footer.
- GraphQL errors become `isError` results.

**With spec 033.** Because tools carry 033's scope `_meta`, `McpApp` mounts a GraphQL surface
the same as a hand-written server: filtered lists, `-32003` refusals and the HTTP step-up. That
takes one small addition to `mbr-auth-server`, `McpAppBuilder::server_with_tools`, since a
surface built at run time can't implement the static `ToolCatalog`.

**Safety checks.** Classification helpers let a service's tests assert that every root field
was exposed or excluded on purpose.

## Technical Context

**Language/Version**: Rust 2024, the workspace toolchain (1.99.1).

**Primary Dependencies**:
- Always: `rmcp` (server model and handler), `async-graphql-parser` (SDL), `mbr-mcp-core`
  (`Budget`, `schema::compact_value`, `result`), `serde_json`, `thiserror` and `tracing`. Snake
  case is a small local function, not a new dependency (research R3).
- Feature `async-graphql`: `async-graphql` (`TypeDirective`, `Schema::execute`) and
  `mbr-graphql-axum` (`RequestContext`).
- Feature `auth-server`: `mbr-auth-server` (features `mcp` and `graphql`).
- Feature `otel`: `opentelemetry`.

All are already workspace dependencies; nothing new is added.

**Storage**: N/A.

**Testing**:
- `cargo test`; snapshot tests with `mbr_mcp_testkit::assert_tool_list_matches_snapshot`
  (already in the testkit: R10).
- In-process rmcp calls through `mbr-mcp-http` and `mbr-testkit-http` for the HTTP path.
- `mbr_auth_testkit::capture_spans` for FR-012.

**Target Platform**: Linux servers. The surface and SDL parsing need no tokio or HTTP.

**Project Type**: library crate.

**Performance Goals**:
- The surface is built once at start-up: under 50 ms for a 500-field schema.
- A call adds under 1 ms over the GraphQL execution itself (document building and output
  cutting).

**Constraints**:
- Deterministic tests.
- No argument values or results in telemetry (FR-012).
- The output budget defaults to 20 KB, capped by `mbr_mcp_core::budget::MAX_MAX_BYTES`.

**Scale/Scope**: ThunderForge's merged schema, around 300 root fields with perhaps 40 marked.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | PASS (see Complexity) | The surface, input schemas, selections and classification sit over SDL text, with no async-graphql runtime. Execution is behind the `ToolExecutor` port, and visibility behind `ToolFilter`. The async-graphql executor and the 033 filter are features. Like `mbr-mcp-core`, the crate builds on `rmcp`, the MCP library itself. |
| I. In-memory adapter | PASS | `SchemaExecutor` runs an in-process schema, which is the in-memory case. `FnExecutor` (a closure) covers tests of the server without a schema. |
| II. One line, one file | PASS | The README and `lib.rs` wiring examples run as doctests (SC-006: under 20 lines). The crate has an `llms.md`, there is a guide at `docs/guides/mcp-graphql.md`, and the CHANGELOG gets an entry. |
| III. Strict Rust | PASS | `#![forbid(unsafe_code)]`; `SurfaceError` and `Error` are `thiserror` and `#[non_exhaustive]`; `default = []`; pedantic and nursery clippy. |
| IV. Deterministic tests | PASS | Every test is in-process: no sockets, no clock. The SC-003 equality check is exported as `testkit::assert_tool_matches_request` (feature `testkit`) for services to run on their own schema. |
| V. Observability | PASS | A `mcp.graphql.call` span carries tool, outcome, duration and result bytes. Feature `otel` adds the counters. Values and results are never recorded. |

**Post-design re-check**: PASS. The one cross-crate change, `McpAppBuilder::server_with_tools`
in `mbr-auth-server`, is additive. It reuses `ToolScopes::from_tools`, so the validation is the
same as for static servers.

## Project Structure

### Documentation (this feature)

```text
specs/034-mcp-graphql-tools/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/api.md
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-mcp-graphql/
├── Cargo.toml           # features: async-graphql, auth-server, otel, testkit; default = []
├── README.md            # wiring doctest, < 20 lines (SC-006)
├── llms.md
├── src/
│   ├── lib.rs           # re-exports; ReadmeDoctests
│   ├── error.rs         # SurfaceError, CallError
│   ├── directive.rs     # `mcp` TypeDirective (feature async-graphql), MCP_DIRECTIVE_SDL
│   ├── surface.rs       # McpSurface::from_sdl / from_schema, GraphQlTool
│   ├── input.rs         # argument types -> JSON Schema (depth limit, custom scalars)
│   ├── selection.rs     # default selection sets (objects, interfaces, unions, fallback)
│   ├── document.rs      # operation text + variables for a call; argument pre-checks
│   ├── output.rs        # Budget-cut rendering with the footer
│   ├── executor.rs      # ToolExecutor port, FnExecutor, SchemaExecutor (feature async-graphql)
│   ├── filter.rs        # ToolFilter port, AllowAll, ScopeFilter (scopes from a closure)
│   ├── server.rs        # GraphQlToolServer: rmcp ServerHandler
│   ├── classify.rs      # Classification: assert_classified(not_exposed)
│   ├── auth.rs          # feature auth-server: GrantFilter, McpAppGraphQl::graphql_tools
│   ├── metrics.rs       # spans, otel counters
│   └── testkit.rs       # feature testkit: assert_tool_matches_request
└── tests/
    ├── fixtures/lore.rs # the shared test schema (marked, unmarked, every type shape)
    ├── snapshots/lore-tools.json
    ├── surface.rs       # US1 + build errors (FR-011)
    ├── call.rs          # US2: equality with GraphQL, selection, budget, errors, bad args
    ├── filter.rs        # US3 with ScopeFilter
    ├── classify.rs      # US4
    ├── auth.rs          # US3.3 through McpApp + bearer (feature auth-server)
    └── no_values.rs     # FR-012

crates/mbr-auth-server/src/mcp/app.rs   # + McpAppBuilder::server_with_tools(path, tools, factory)
docs/guides/mcp-graphql.md
```

**Structure Decision**: one library crate in `crates/`, with optional adapters behind features.
A separate `-core` crate isn't worth it here: the "core" is SDL to tool descriptions, and it
already has no runtime dependencies beyond the parser. The constitution's split exists to keep
vendor SDKs out of business code, and this crate's only vendor is the MCP library, as for
`mbr-mcp-core`.

## Complexity Tracking

| Deviation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| No separate `mbr-mcp-graphql-core` crate | The SDL logic is already free of runtimes; the executor and filter are ports with features | Two crates for about 1,500 lines doubles the adoption surface for no swap benefit; the `mbr-mcp-*` family sets the precedent |
| Touches `mbr-auth-server` (`server_with_tools`) | `ToolCatalog` is static and a schema surface is built at run time | Re-implementing scope filtering and step-up here would give two answers for one scope model (033 SC-008) |
| Feature `auth-server` depends on 033, unreleased at planning time | US3.3 needs the documented adapter | Without the feature, the crate works with any `ToolFilter`; the feature waits for #52 to merge |
