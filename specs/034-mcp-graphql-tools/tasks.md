---
description: "Tasks for 034: mbr-mcp-graphql, MCP tools generated from a GraphQL schema"
---

# Tasks: mbr-mcp-graphql

**Input**: Design documents from `specs/034-mcp-graphql-tools/`: plan.md, spec.md, research.md (R1–R13), data-model.md, contracts/api.md, quickstart.md.

**Tests**: These are required. The constitution (IV) makes core logic test-first, and every user story has an independent test. Within each story, write the test first and watch it fail.

**Conventions**:
- Paths are relative to the repo root; the crate is `crates/mbr-mcp-graphql`.
- Test files start with `#![allow(clippy::unwrap_used, clippy::expect_used)]`, and each `[[test]]` in `Cargo.toml` carries `required-features`.
- Run checks with `CARGO_BUILD_JOBS=4 nice cargo …`.
- Commit (signed, explicit files) at each checkpoint.

## Phase 1: Setup

- [X] T001 Create `crates/mbr-mcp-graphql/` with `Cargo.toml`, `src/lib.rs` (`#![forbid(unsafe_code)]`, the crate doc header), `README.md` and `llms.md` stubs.
  - Features: `default = []`; `async-graphql` (dep:async-graphql, dep:mbr-graphql-axum with `axum`); `auth-server` (`async-graphql`, dep:mbr-auth-server with `mcp`, `graphql`); `otel` (dep:opentelemetry with `metrics`); `testkit`.
  - Always: `rmcp` (`server`), `async-graphql-parser`, `mbr-mcp-core`, `serde`, `serde_json`, `thiserror`, `tracing`, `http`, `futures`.
  - Dev-dependencies: `async-graphql`, `mbr-mcp-testkit`, `mbr-auth-testkit`, `mbr-mcp-http`, `mbr-testkit-http`, `tokio` (`rt-multi-thread`, `macros`).
  - Add `mbr-mcp-graphql` to the root `[workspace.dependencies]` only once a member uses it.
  - No new crates.io dependency (plan: Technical Context). Check `make deps-check deny`.
- [X] T002 [P] Write the shared fixture schema in `crates/mbr-mcp-graphql/tests/fixtures/lore.rs`, used by every test file:
  - Query: `searchLore(text: String!, limit: Int = 10, kind: LoreKind)` marked `lore:read`; `entry(id: ID!)` marked `lore:read`, returning `Entry` (with a nested `author: Person` and a `related(first: Int!)` field that must be skipped); `node(id: ID!)` marked, returning an interface `Node`; `feed` marked, returning a union `FeedItem`; `opaque` marked, returning `Locked`, whose fields all need arguments; `health` unmarked.
  - Mutation: `writeLore(input: NewEntry!)` marked `lore:write`, with writes "a lore entry". `NewEntry` has a `tags: [String!]`, an enum, a custom scalar `DateTime`, and a recursive `parent: NewEntry`.
  - Resolvers count their calls (an `Arc<AtomicUsize>` in the schema data), so tests can assert "nothing ran".
  - Expose `schema()` and `sdl()`.

## Phase 2: Foundational

- [X] T003 Write `crates/mbr-mcp-graphql/src/error.rs`, all `thiserror` and `#[non_exhaustive]`:
  - `SurfaceError { Parse(String), Invalid(Vec<Problem>) }`.
  - `Problem`: `MissingScope { field }`, `Subscription { field }`, `NotRoot { field }`, `Upload { field, argument }`, `DuplicateName { name, first, second }`, `WritesOnQuery { field }`, `UnknownType { field, type_name }`. Each `Display` names the field as `Type.field`; `Invalid` lists every problem, sorted.
  - `CallError { UnknownTool(String), InvalidArgument { name, reason } }`, mapped to rmcp `invalid_params`.
- [X] T004 [P] Write `crates/mbr-mcp-graphql/src/directive.rs`: `MCP_DIRECTIVE_SDL = "directive @mcp(scope: String!, writes: String) on FIELD_DEFINITION"`. Under feature `async-graphql`, add `#[TypeDirective(location = "FieldDefinition")] pub fn mcp(scope: String, writes: Option<String>) {}` (R1). Include a unit test showing `Schema::sdl()` contains `@mcp(scope: "lore:read")` on a marked field.
- [X] T005 [P] Write `snake_case(&str)` in `crates/mbr-mcp-graphql/src/surface.rs` (R3). It splits on lower→upper and letter→digit boundaries: `searchLore` gives `search_lore`, `getHTTPStatus2` gives `get_http_status2`. Add unit tests.

**Checkpoint**: the crate builds with no features and with `async-graphql`.

## Phase 3: User Story 1 - Mark fields, get tools (P1) 🎯 MVP

**Goal**: marked root fields become tools, with descriptions, input schemas and annotations.

**Independent test**: the fixture's tool list matches `tests/snapshots/lore-tools.json`.

- [X] T006 [P] [US1] Write the failing tests in `crates/mbr-mcp-graphql/tests/surface.rs` (required-features `async-graphql`):
  - a snapshot via `mbr_mcp_testkit::assert_tool_list_matches_snapshot(&surface.rmcp_tools(), "tests/snapshots/lore-tools.json")`;
  - exactly the marked fields, queries first, in SDL order;
  - `health` absent;
  - the read-only hint on queries, none on `write_lore`, whose description ends "Writes: a lore entry";
  - `_meta` `{"io.mbround18/scopes": ["lore:read"]}`;
  - SC-002: append an argument to `searchLore` in the SDL text and rebuild; the input schema gains it;
  - an empty schema gives no tools, not an error.
- [X] T007 [P] [US1] Write the failing build-error tests in `crates/mbr-mcp-graphql/tests/surface.rs`, one per `Problem` from hand-written SDL using `MCP_DIRECTIVE_SDL`. Cover all seven: a mark without a scope or an empty one, a subscription, a non-root field, an `Upload` argument (including inside an input object), a query and mutation of one name, `writes` on a query, and an unknown type. Also check two problems at once are both reported.
- [X] T008 [US1] Write `crates/mbr-mcp-graphql/src/input.rs` (R4).
  - Map argument types to JSON Schema: scalars, enums with their values, input objects (`additionalProperties: false`, `required` for non-null), lists, `@oneOf` as `oneOf`, and defaults and descriptions.
  - Custom scalars become `string` with the scalar's description, unless mapped with `SurfaceBuilder::scalar`.
  - Input objects nest to `max_input_depth` (default 5). A cycle or extra depth becomes `{"type":"object","description":"<Type> (nested too deep to describe)"}`.
  - Finish with `mbr_mcp_core::schema::compact_value`.
- [X] T009 [US1] Write `crates/mbr-mcp-graphql/src/selection.rs` (R5).
  - Objects: scalar and enum fields, plus one level of object fields. Skip fields with any required argument.
  - Interfaces: `__typename` plus their fields. Unions: `__typename` only.
  - When the selection would be empty, use `__typename` and append " (returns only the type name)" to the description.
  - Keep SDL order.
- [X] T010 [US1] Write `McpSurface`, `SurfaceBuilder` and `GraphQlTool` in `crates/mbr-mcp-graphql/src/surface.rs`, following data-model.md:
  - `from_sdl`, plus `from_schema` under feature `async-graphql`.
  - Find the root types from the `schema {}` block, or by the names `Query` and `Mutation`.
  - Validate the marks:
    - scope: "Required and non-empty: `[a-z0-9:_.-]{1,64}`";
    - writes: "Optional and mutations only, at most 200 characters";
    - "Allowed only on fields of the query and mutation root types".
  - Collect every `Problem` before failing.
  - Build each tool: name, description (or `"<Operation> <field>"`), input schema, annotations, scope, writes, selection, `arguments: Vec<ArgSpec>` and `returns_list`.
  - Add `tools()`, `tool(name)`, and `rmcp_tools()` (`_meta` `io.mbround18/scopes`, title = field name).
- [X] T011 [US1] Bless the snapshot with `MBR_UPDATE_SNAPSHOTS=1`, review `tests/snapshots/lore-tools.json` by hand against R4 and R5, then make T006 and T007 pass. Run clippy with `--all-targets`.

**Checkpoint**: US1 is complete. Commit.

## Phase 4: User Story 2 - Call a tool, get the same data as the API (P1)

**Goal**: calls run the GraphQL operation in-process. They return the same data, cut to the budget; errors come back as tool errors.

**Independent test**: for every fixture tool, the tool result's data equals the GraphQL request's data.

- [X] T012 [P] [US2] Write the failing tests in `crates/mbr-mcp-graphql/tests/call.rs` (required-features `async-graphql,testkit`):
  - SC-003: `testkit::assert_tool_matches_request` for every tool, with representative arguments;
  - the `entry` result includes `author { … }` but not `related`;
  - `opaque` returns `{"__typename":"Locked"}`;
  - a 200-item `searchLore` with `max_bytes(2_000)` keeps leading items and ends with `Budget`'s footer;
  - a resolver error gives `is_error: true` with the message;
  - partial data gives the data, then the errors;
  - an unknown argument, a missing required argument, and a string for `limit: Int` each give `invalid_params` naming the argument, with the resolver counter still at 0;
  - an unknown tool gives `invalid_params` "unknown tool".
- [X] T013 [US2] Write `crates/mbr-mcp-graphql/src/document.rs` (R6).
  - `build(tool, args: &Map) -> Result<(String, Map), CallError>`: the operation text `query|mutation <PascalName>($a: T, …) { field(a: $a, …) { selection } }`, declaring only the supplied arguments; values travel as variables.
  - Pre-checks: no unknown names, required arguments present, and top-level JSON types matching scalars and enums.
  - Add unit tests for the text and each refusal.
- [X] T014 [P] [US2] Write `crates/mbr-mcp-graphql/src/executor.rs`:
  - `ToolCall<'a> { tool, document, variables, parts: Option<&'a Parts> }`;
  - `ExecResult { data, errors: Vec<GraphQlError { message, path }> }`;
  - the `ToolExecutor` trait (RPITIT, `Send`), and `FnExecutor`;
  - feature `async-graphql`: `SchemaExecutor<Q, M, S>` with `.request_context(impl mbr_graphql_axum::RequestContext)`, applied with `parts` when present (R7).
- [X] T015 [P] [US2] Write `crates/mbr-mcp-graphql/src/output.rs` (R9).
  - Compact JSON of `data[field]`. Lists keep leading items while `Budget::try_spend` allows, then the `footer()` line. A non-list result over budget becomes a notice with the footer.
  - Fill `structured_content` when the result fits.
  - Map errors as in the data-model ExecResult table.
- [X] T016 [US2] Write `GraphQlToolServer` in `crates/mbr-mcp-graphql/src/server.rs`:
  - an rmcp `ServerHandler` and `Clone` (`Arc` inside); `new(surface, executor)`, `.max_bytes(n)` (default 20,000, clamped by `MAX_MAX_BYTES`);
  - `get_info` enables tools;
  - `list_tools` returns `rmcp_tools()`;
  - `call_tool` reads the request `Parts` from the context extensions, then: lookup → `document::build` → `execute` → `output`.
- [X] T017 [US2] Write `testkit::assert_tool_matches_request(server, schema, tool, args)` in `crates/mbr-mcp-graphql/src/testkit.rs` (feature `testkit`). It runs the tool, then the same document and variables directly against `schema`, and compares `data[field]`. Make T012 pass.

**Checkpoint**: US1 and US2 make a working MVP over stdio or `mbr-mcp-http`. Commit.

## Phase 5: User Story 3 - Each caller sees only what they may use (P2)

**Goal**: per-caller visibility and refusals, plus the 033 integration.

**Independent test**: two callers with different scopes list and call tools.

- [X] T018 [P] [US3] Write the failing tests in `crates/mbr-mcp-graphql/tests/filter.rs` (required-features `async-graphql`):
  - through `mbr-mcp-http` with `ScopeFilter` reading a test header into scopes, a `lore:read` caller lists the four read tools and not `write_lore`;
  - calling `write_lore` gives "unknown tool", with the resolver counter at 0;
  - a caller with both scopes sees everything;
  - no `Parts` (stdio) with `ScopeFilter` shows nothing.
- [X] T019 [US3] Write `crates/mbr-mcp-graphql/src/filter.rs`:
  - the `ToolFilter` trait (`allows(parts, tool) -> bool`);
  - `AllowAll` (the default);
  - `ScopeFilter::new(Fn(&Parts) -> Option<HashSet<String>>)`, where an exact scope match allows.

  Apply the filter in `GraphQlToolServer::list_tools` and `call_tool`; a hidden tool answers like an unknown one. Add `.filter(f)`. Make T018 pass.
- [ ] T020 [US3] **Blocked on #52 being on `main`.** Add `McpAppBuilder::server_with_tools(path, tools: Vec<Tool>, factory)` in `crates/mbr-auth-server/src/mcp/app.rs`.
  - `server(path, factory)` delegates to it with `S::tools()`; the bounds are `S: ServerHandler + Send + 'static`.
  - Add a test in `crates/mbr-auth-server/tests/mcp.rs`: a server whose tools are passed in is filtered and stepped up like `Lore`. Add a CHANGELOG line.
- [ ] T021 [US3] Write `crates/mbr-mcp-graphql/src/auth.rs` (feature `auth-server`):
  - `GrantFilter`, which reads `GrantIdentity` from `parts.extensions` and uses `who.has(&tool.scope)`, so inclusion applies;
  - the `McpAppGraphQl` extension trait on `McpAppBuilder`, whose `graphql_tools(path, server)` calls `server_with_tools(path, server.surface().rmcp_tools(), move || server.clone())`.
- [ ] T022 [US3] Write `crates/mbr-mcp-graphql/tests/auth.rs` (required-features `auth-server`), reusing 033's test pattern (an `AuthorizationServer` with `MemGrantStore`, `FakeClock` and a consent that approves):
  - a `lore:read` token lists `search_lore`, `entry`, `node`, `feed` and `opaque`;
  - calling `write_lore` over HTTP gives `403` with `scope="lore:read lore:write"`;
  - after a step-up to `lore:write`, `write_lore` succeeds and matches the GraphQL request;
  - with `SchemaExecutor::request_context(GrantContext)`, a resolver using `ScopeGuard` sees the same subject;
  - a mark naming an undeclared scope fails `McpApp::finish()`, naming the tool.

**Checkpoint**: commit (T018–T019 can land before #52; T020–T022 after).

## Phase 6: User Story 4 - Keep the exposure deliberate (P3)

**Goal**: the service's tests prove every root field was classified on purpose.

**Independent test**: the helper fails on an unclassified field, a marked subscription and a marked upload.

- [X] T023 [P] [US4] Write the failing tests in `crates/mbr-mcp-graphql/tests/classify.rs` (required-features `async-graphql`):
  - the fixture with `not_exposed = ["Query.health"]` passes;
  - without it, the check fails naming `Query.health`;
  - a stale `"Query.gone"` gives `UnknownNotExposed`;
  - `"Query.searchLore"` both listed and marked gives `NotExposedButMarked`;
  - from hand-written SDL: a marked subscription, and an `Upload` nested in an input object (reported by its dotted path);
  - `assert_classified` panics with one line per finding.
- [X] T024 [US4] Write `crates/mbr-mcp-graphql/src/classify.rs` (R11):
  - `Classification::from_sdl` and `from_schema`;
  - `check(not_exposed) -> Vec<Finding>`, sorted;
  - `assert_classified(not_exposed)`;
  - `Finding` variants: `Unclassified { type_name, field }`, `MarkedSubscription { field }`, `UploadArgument { type_name, field, argument }`, `NotExposedButMarked { type_name, field }`, `UnknownNotExposed { name }`.

  Make T023 pass.

**Checkpoint**: commit.

## Phase 7: Polish & cross-cutting

- [X] T025 [P] Add telemetry in `crates/mbr-mcp-graphql/src/metrics.rs` and `server.rs` (R12):
  - the `mcp.graphql.call` span, with `mcp.tool.name`, `graphql.operation.type`, `outcome` (`ok`, `graphql_error`, `invalid_arguments`, `denied`) and `result.bytes`;
  - feature `otel`: `mbr_mcp_graphql.calls{tool,outcome}` and `mbr_mcp_graphql.denials{tool}`.
- [X] T026 Write `crates/mbr-mcp-graphql/tests/no_values.rs`: calls with distinctive argument values (`"5ecret-dragon-91"`), a resolver error and a refused call, under `mbr_auth_testkit::capture_spans`. Assert `assert_absent` for each value and result string, and that the spans are present (FR-012).
- [X] T027 [P] Write the README wiring doctest, under 20 lines (SC-006): mark one field, `McpSurface::from_schema`, `GraphQlToolServer::new(.., SchemaExecutor::new(schema))`, and mount with `mbr-mcp-http`. Write `llms.md` (Purpose, When not to use, Features, Environment, Wiring example, Test adapter) and the `ReadmeDoctests` include in `lib.rs`.
- [X] T028 [P] Write `docs/guides/mcp-graphql.md`:
  - marking fields, and choosing what to expose;
  - input schemas and custom scalars;
  - default selections and their limits;
  - output budgets;
  - filters, and `McpApp` with 033;
  - the classification test;
  - ThunderForge's migration from `crates/thunderforge-mcp`.

  Link it from `docs/guides/mcp.md` and the root README's MCP line. Add a CHANGELOG Unreleased entry, then run `make llms`.
- [ ] T029 Run the full gate: `make fmt-check llms-check templates-check lint doc check-features deps-check deny test`, then `make clean-house`.
- [ ] T030 After release, tell ThunderForge the crate is ready. Name the `TODO(shared): mcp-tools-from-graphql` markers it replaces (SC-005), and the directive signature, which matches their proposal.

## Dependencies

- Setup (T001–T002), then Foundational (T003–T005), then US1, then US2. US2 needs `GraphQlTool` from US1.
- US3: T018–T019 need US2's server; T020–T022 also need PR #52 on `main`.
- US4 needs only Foundational and US1's SDL handling (`surface.rs` root detection). It can run in parallel with US2 and US3.
- Polish comes after the stories it describes. T029 is last before the PR; T030 comes after the release.

## Parallel opportunities

- T002, T004 and T005 (different files).
- US1: T006 and T007 (tests), then T008 and T009 (input and selection) in parallel before T010.
- US2: T014 and T015 in parallel after T013.
- US4 (T023–T024) alongside US2 or US3.
- Polish: T025, T027 and T028.

## Implementation strategy

1. **MVP = US1 + US2**: tools listed and callable over stdio or `mbr-mcp-http`, with data identical to the API. ThunderForge can adopt from here with its own filter.
2. **US3**: the filter first (T018–T019), then the 033 integration once #52 lands.
3. **US4**: the classification helpers, which ThunderForge's tests rely on.
4. **Polish**: telemetry, docs and the gate, then the PR.
