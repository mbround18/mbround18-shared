# Feature Specification: mbr-mcp-graphql, MCP tools generated from a GraphQL schema

**Feature Branch**: `034-mcp-graphql-tools`

**Created**: 2026-12-21

**Status**: Draft

**Input**: ThunderForgeVTT's inbox proposal `2026-12-14-mcp-tools-from-graphql` (from their spec 107), adopted by the owner on 2026-12-21. It is not blocking: ThunderForge builds it as `crates/thunderforge-mcp`, marked `TODO(shared): mcp-tools-from-graphql`, with no ThunderForge types in it, so it can move here unchanged.

## Context

A service with a GraphQL API that wants to offer MCP tools has two poor options today:
- **Hand-write each tool.** That is a second surface to keep in step with the API, and it drifts.
- **Expose one "run any GraphQL" tool.** Nothing is opt-in, scopes can't be checked per tool, and the assistant has to write queries against a schema it can't see.

The schema already holds what a tool needs: names, arguments, types and descriptions. This feature generates the tools from the schema. The service marks which fields become tools and which scope each needs, and the tools then follow the schema as it changes.

It pairs with spec 033: the caller's scopes from a verified grant decide which tools that caller sees and may run.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Mark fields, get tools (Priority: P1)

A service developer marks GraphQL query and mutation fields as MCP tools, each with the scope it needs and, for mutations, what it writes. The MCP server lists exactly those tools. Each tool's description and input schema come from the field.

**Why this priority**: It is the feature: one source of truth for the API and the tools.

**Independent Test**: A test schema with marked and unmarked fields; the tool list is compared to a snapshot.

**Acceptance Scenarios**:

1. **Given** a schema with marked and unmarked root fields, **When** the surface is built, **Then** it lists exactly the marked fields as tools, named after the field, with the field's description.
2. **Given** a marked field with arguments of scalar, enum, input-object, list and non-null types, **When** its tool is listed, **Then** its input schema describes those arguments, with non-null arguments required and argument descriptions included.
3. **Given** a marked field that gains an argument, **When** the surface is rebuilt, **Then** its tool's input schema includes the argument, with no other code change.
4. **Given** a marked query, **When** it is listed, **Then** it is annotated as read-only; a marked mutation is not, and carries its `writes` note.

---

### User Story 2 - Call a tool, get the same data as the API (Priority: P1)

An assistant calls a tool with arguments. The service runs the matching GraphQL operation in-process and returns the result, shaped and sized for a model.

**Why this priority**: Listing tools without running them is useless; results must match the API exactly.

**Independent Test**: For each tool in the test schema, compare the tool result to the equivalent GraphQL request's data.

**Acceptance Scenarios**:

1. **Given** a tool call with valid arguments, **When** it runs, **Then** the result holds the same data as the equivalent GraphQL request with the default selection.
2. **Given** a field returning an object, **When** no selection is given, **Then** the default selection includes its scalar and enum fields and one level of nested object fields, and skips any field that has required arguments.
3. **Given** a result larger than the output budget, **When** it is returned, **Then** it is cut to the budget with the standard footer saying what was left out.
4. **Given** a GraphQL error (validation, resolver error, or not found), **When** the tool returns, **Then** it is a tool error result with the message, not a protocol failure.
5. **Given** arguments that don't match the input schema, **When** the tool is called, **Then** it fails with a clear error naming the argument, before anything runs.

---

### User Story 3 - Each caller sees only what they may use (Priority: P2)

Different callers hold different scopes. Each sees and may call only the tools whose scope they hold.

**Why this priority**: Tools that write data must be gated; listing tools a caller can't use wastes the model's context.

**Independent Test**: Two callers with different scopes list and call tools.

**Acceptance Scenarios**:

1. **Given** a caller without a tool's scope, **When** it lists tools, **Then** that tool is not listed.
2. **Given** a caller without a tool's scope, **When** it calls the tool anyway, **Then** the call is refused and nothing runs.
3. **Given** a caller verified by spec 033's bearer check, **When** tools are filtered, **Then** the grant's scopes are what the filter uses, through a documented adapter.

---

### User Story 4 - Keep the exposure deliberate (Priority: P3)

The service's own tests check that every root field was classified on purpose, so a new field is never exposed or forgotten by accident.

**Why this priority**: It keeps the surface safe as the schema grows; it runs in the service's test suite, not at run time.

**Independent Test**: The helper fails on a schema with an unclassified root field, a marked subscription, or a marked field that takes a file upload.

**Acceptance Scenarios**:

1. **Given** a root field that is neither marked nor on the service's not-exposed list, **When** the classification check runs, **Then** it fails naming the field.
2. **Given** a marked subscription field, **When** the check runs, or the surface is built, **Then** it fails: subscriptions are never tools.
3. **Given** a marked field with a file-upload argument, **When** the check runs, or the surface is built, **Then** it fails naming the argument.

### Edge Cases

- A mark with no scope is invalid: building fails, naming the field.
- Two marked fields that would make the same tool name (a query and a mutation of the same name) fail the build, naming both.
- Recursive input types are described to a fixed depth and then marked as an open object, so the schema stays finite.
- Custom scalars are described as strings unless the service maps them, and carry the scalar's description.
- A default selection that would be empty (an object whose fields all need arguments) falls back to `__typename`, and is reported in the tool's description.
- Interfaces and unions in results select `__typename` plus the fields common to every member.
- A schema with no marked fields gives an empty tool list, not an error.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The crate MUST provide a schema directive that marks a query or mutation field as an MCP tool, with a required `scope` and an optional `writes` note.
- **FR-002**: The crate MUST build a tool surface from the schema's definition, reading the marks; it MUST NOT need code per tool.
- **FR-003**: Each tool MUST have the field's name, the field's description, an input schema derived from its arguments, its scope, its `writes` note, and annotations (read-only for queries).
- **FR-004**: Input schemas MUST cover scalars, enums, input objects, lists and non-null (as required), MUST carry argument descriptions and defaults, and MUST be compacted the same way as `mbr-mcp-core`'s hand-written tools.
- **FR-005**: Each tool MUST have a default selection set as described in User Story 2, scenario 2.
- **FR-006**: The crate MUST provide an MCP server handler that lists and calls the tools, and runs calls through an executor port the service implements; an executor for an in-process async-graphql schema MUST ship with it.
- **FR-007**: Results MUST be cut to an output budget with the standard footer from `mbr-mcp-core`.
- **FR-008**: GraphQL errors MUST become tool error results; protocol errors are kept for malformed requests.
- **FR-009**: The crate MUST provide a filter port that decides, per caller, which tools are visible and callable; calls to a tool that isn't visible MUST be refused before anything runs.
- **FR-010**: The crate MUST provide classification helpers for the service's tests (User Story 4).
- **FR-011**: Building the surface MUST fail with a clear, stable error for: a mark without a scope, a marked subscription, a marked upload argument, and duplicate tool names.
- **FR-012**: Calls MUST emit OpenTelemetry spans (tool, outcome, duration, result size) and MUST NOT record argument values or results.

### Key Entities

- **Mark**: the directive on a field: scope, and optionally what it writes.
- **Tool surface**: the tools built from one schema.
- **Tool**: name, description, input schema, annotations, scope, writes note, default selection.
- **Executor**: runs a tool's operation with arguments for a caller and returns data or errors.
- **Filter**: decides, per caller, which tools are visible.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: For a test schema, the tool list matches its snapshot exactly: every marked field and no unmarked one.
- **SC-002**: Adding an argument to a marked field changes its tool's input schema with zero changes outside the schema.
- **SC-003**: For every tool in the test schema, the tool result's data equals the equivalent GraphQL request's data.
- **SC-004**: A caller never sees or runs a tool whose scope it lacks, in every case in the test suite.
- **SC-005**: ThunderForge replaces `crates/thunderforge-mcp` with this crate without changing its schema marks.
- **SC-006**: A service exposes its first tool by adding one mark and fewer than 20 lines of wiring.

## Assumptions

- The crate name is `mbr-mcp-graphql`, in the `mbr-mcp-*` family; the proposal left the name open.
- The GraphQL library is async-graphql, which the workspace already uses (`mbr-graphql-axum`); the directive is an async-graphql type directive, re-exported so services don't define it.
- The MCP library is rmcp, as in `mbr-mcp-core`.
- Tool names are the field names in snake case; where a service wants another name, the mark may later gain an optional `name`.
- The snapshot test runs in-process; `mbr-mcp-testkit`'s snapshot helper takes a stdio client today, so a variant taking a tool list is added.
- Generated tools carry their scopes in the tool's `_meta` exactly as spec 033 defines (`io.mbround18/scopes`, R13 there). So 033's `McpApp` validates, filters, enforces and steps them up like hand-written rmcp tools, and the scope list is published from the same declarations. The executor puts the caller's `GrantIdentity` into the operation's data, so the fields' own `ScopeGuard`s apply as well (033 FR-030).
- 033's `Scoped` server and step-up check replace this crate's own filter port when 033 is used; the `ToolFilter` port remains for services without 033.

## Out of Scope

- Subscriptions as tools, and MCP resources or prompts generated from the schema.
- Caller-chosen selection sets; a later option may let the assistant ask for more fields.
- File uploads through tools.
- Schemas from other GraphQL libraries or remote GraphQL servers (the executor port leaves room for one later).
