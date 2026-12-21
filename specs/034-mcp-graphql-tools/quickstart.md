# Quickstart: validating mbr-mcp-graphql

## 1. Unit and surface tests (no network)

```sh
cargo test -p mbr-mcp-graphql --features async-graphql,testkit
```

They use `tests/fixtures/lore.rs`, a schema with:
- marked and unmarked queries and mutations;
- every argument shape: scalar, enum, input object, list, non-null, default, a recursive input,
  a custom scalar;
- object, interface and union results;
- a field whose subfields all need arguments.

Expected results:
- **SC-001**: `tests/surface.rs` matches `tests/snapshots/lore-tools.json` exactly.
  `MBR_UPDATE_SNAPSHOTS=1` re-blesses it after an intended change.
- **SC-002**: a test adds an argument to a marked field's SDL and sees the tool's input schema
  gain it, with no other change.
- **FR-011**: each invalid mark gives the named `Problem`:
  - a mark without a scope;
  - a marked subscription;
  - an upload argument;
  - duplicate names;
  - `writes` on a query;
  - a mark on a non-root field.

## 2. Calls equal the API (SC-003)

`tests/call.rs` uses `testkit::assert_tool_matches_request` for every tool in the fixture.
Expected:
- the data is equal;
- an over-budget list is cut, with the footer;
- a resolver error is an `is_error` result, not a protocol error;
- an unknown or missing argument is `invalid_params` naming it, and the resolver's call counter
  stays at 0.

## 3. Scopes (SC-004)

- `tests/filter.rs`, with `ScopeFilter`: two callers list different tools. Calling a hidden tool
  is refused, and the resolver doesn't run.
- `tests/auth.rs` (feature `auth-server`; needs spec 033 on `main`), through `McpApp` and a
  bearer token:
  - a `lore:read` grant lists `search_lore` only;
  - calling `write_lore` over HTTP gets `403 insufficient_scope` with
    `scope="lore:read lore:write"`;
  - after a step-up, the call succeeds and matches the GraphQL request.

```sh
cargo test -p mbr-mcp-graphql --all-features
```

## 4. Telemetry (FR-012)

`tests/no_values.rs` runs calls with distinctive argument values under `capture_spans`.
Expected: no span or event contains an argument value or a result.

## 5. Adoption (SC-005, SC-006)

- The README's wiring example compiles as a doctest and is under 20 lines.
- ThunderForge swaps `crates/thunderforge-mcp` for this crate, keeping its `@mcp` marks. That is
  checked in its repository after release; the `mcp` directive's signature here matches their
  proposal: `scope: String!`, `writes: String`.
