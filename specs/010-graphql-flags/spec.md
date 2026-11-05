# Feature Specification: GraphQL Axum Integration and Runtime Feature Flags

**Feature Branch**: `010-graphql-flags`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-graphql-axum (schema hardening, POST/WS handlers with RequestContext hook, WS init auth, error mapping, export-schema, bless test, SDL contract compare, sdl_hash build helper) and mbr-flags (FlagStore ArcSwap snapshot, FlagsSource env/file/mem, typed Flags, scoped overrides, axum + GraphQL injection)"

**Research**: `docs/research/03-server-observability-patterns.md` §6–7, §10, "Recommended split"; `docs/research/05-mcp-ts-contracts-patterns.md` §B3

## Context

Five sibling repos (nats-map, finops, bopomofo, viki, mimir) build an `async-graphql` schema on axum, and each re-solves the same five problems differently. Hardening: finops caps depth 12 / complexity 1000 and disables introspection in prod, viki reads 12 / 1200 from env, mimir hard-codes 6 / 200, nats-map and bopomofo set none. Per-request context: nats-map pulls `CurrentPrincipal` and a `RequestCache` from axum extensions into `request.data()`, viki injects JWT claims, bopomofo an `Auth` enum, finops a scope; the WebSocket path repeats it with viki's `on_connection_init` payload auth. Errors: bopomofo uses `extend_with code`, finops rewrites unclassified errors to `INTERNAL` and attaches `requestId`; the others leak messages. Schema export: three subcommands (`export-schema`, `server schema`, `EXPORT_SCHEMA_PATH`), two snapshot conventions (`FINOPS_UPDATE_SNAPSHOT=1`, `MIMIR_SCHEMA_BLESS=1`), and the only order-insensitive SDL comparison lives in nats-map `sdl_matches.rs`. Runtime flags exist in three shapes: nats-map `flags.rs` (`Flags` in an `ArcSwap` `FlagStore`, `FlagsSource`, file hot-reload behind `watch`), finops `RuntimeFlags::from_environment` with per-household sealed overrides, bopomofo flags in Mongo. This feature lifts the best of each into `mbr-graphql-axum` and `mbr-flags`, so a schema is hardened, served, exported and contract-checked with one builder, and flags are runtime-driven everywhere, as the global rule requires.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - API author serves a hardened async-graphql schema with per-request context (Priority: P1)

An API author passes their `Schema` roots to `GraphqlApp::builder()`, implements `RequestContext` to pull a principal and a request cache out of axum extensions, and mounts the returned router at `/graphql`. Depth and complexity limits, introspection and GraphiQL are decided from env, errors come back with stable `code` and `requestId` extensions, and internals never leak.

**Why this priority**: This is the surface every GraphQL service touches on every request; without it the rest of the feature has nothing to export or flag.

**Independent Test**: A `oneshot` suite (003 `mbr-testkit-http`) posts queries to a fixture schema and asserts depth/complexity rejection, introspection off by default, `code`/`requestId` extensions, and that a resolver reading the injected principal sees the value placed in extensions by a test layer.

**Acceptance Scenarios**:

1. **Given** default config, **When** a query nests 13 levels deep, **Then** the response is a GraphQL error with `code: "QUERY_TOO_DEEP"` and no data; 12 levels succeed.
2. **Given** `GRAPHQL_INTROSPECTION` unset and not a dev build, **When** `__schema` is queried, **Then** it is rejected; with `GRAPHQL_INTROSPECTION=true` it succeeds.
3. **Given** a request whose extensions hold `CurrentPrincipal`, **When** a resolver calls `ctx.data::<CurrentPrincipal>()`, **Then** it gets that value and a fresh `RequestCache` per request.
4. **Given** a resolver returning an `mbr-errors` error with code `NOT_FOUND`, **When** the response is built, **Then** `extensions.code == "NOT_FOUND"` and `extensions.requestId` equals the 005 `RequestId`.
5. **Given** a resolver that panics or returns an unclassified `anyhow` error, **When** the response is built, **Then** the message is replaced by "internal error", `code: "INTERNAL"`, and the original is logged at `error` with the request id.

---

### User Story 2 - API author serves subscriptions over WebSocket with payload auth (Priority: P2)

An API author enables the WebSocket handler, and the browser connects with `graphql-transport-ws` or `graphql-ws`; the `connection_init` payload (e.g. a token) is handed to an app-supplied async hook that returns data for the connection or rejects it, and the same `RequestContext` populates per-operation data.

**Why this priority**: nats-map, viki and mimir all ship subscriptions; viki's payload auth is the only one that works when cookies are unavailable to the WS upgrade. Depends on US1.

**Independent Test**: A `spawn()` (005) real-port test opens a WS client, sends `connection_init` with a good and a bad payload, and asserts the subscription streams in the first case and the socket closes with code 4403 in the second.

**Acceptance Scenarios**:

1. **Given** a client offering `graphql-transport-ws`, **When** it upgrades, **Then** the server accepts with that protocol (`ALL_WEBSOCKET_PROTOCOLS`).
2. **Given** an `on_connection_init` hook that rejects, **When** the payload is invalid, **Then** the server closes the socket with 4403 and the reason string from the hook.
3. **Given** an accepted connection, **When** a subscription runs, **Then** each operation's context carries the data the hook returned.

---

### User Story 3 - Contributor keeps the committed SDL and the TypeScript contract in sync (Priority: P2)

A contributor changes a type; `cargo test` fails with a normalised SDL diff; they run the test with `<PREFIX>_SCHEMA_BLESS=1` (or `<bin> export-schema`) to rewrite `packages/contracts/schema.graphql`; the build script's `CONTRACT_SDL_HASH` changes, which 012's TS codegen check picks up.

**Why this priority**: Schema drift between Rust and TS is the most common cross-boundary bug in the sibling repos; the constitution requires one SDL for both sides. Independent of request handling.

**Independent Test**: Reorder two fields and add a description in the fixture SDL — the contract test passes; rename a field — it fails and names the field; run with bless — the file is rewritten and the test passes.

**Acceptance Scenarios**:

1. **Given** the committed SDL differs only in field order, descriptions or directives, **When** `assert_sdl_matches` runs, **Then** it passes.
2. **Given** a removed field, **When** the contract test runs, **Then** it fails with a diff that names the type and field.
3. **Given** `EXAMPLE_SCHEMA_BLESS=1`, **When** the test runs, **Then** it writes the SDL to the configured path and passes; with the variable unset nothing is written.
4. **Given** `apps/example-service export-schema --out path`, **When** run, **Then** the SDL is written and the process exits 0 without starting a server.
5. **Given** a `build.rs` using `sdl_hash`, **When** the SDL file changes, **Then** `env!("CONTRACT_SDL_HASH")` changes and `cargo:rerun-if-changed` points at the SDL file.

---

### User Story 4 - Operator flips a feature at runtime without a redeploy (Priority: P1)

An operator sets `FLAG_NEW_CHECKOUT=true` in the environment or edits a mounted flags file; the service picks up the change (immediately for files when `watch` is enabled, on restart for env), handlers read it via an axum extractor, and GraphQL resolvers via `ctx.data::<FlagsSnapshot<MyFlags>>()`. Flags never require a cargo feature.

**Why this priority**: The global rule "flags must be runtime-driven" has no shared implementation yet; features in 006–011 want to gate behaviour and each would otherwise invent its own.

**Independent Test**: A test writes a flags file, starts a `FlagStore` with the `File` source and the `watch` feature, modifies the file, and asserts the next snapshot reflects it within one event (no sleep; the watcher's channel is awaited); the same `Flags` struct loads from an `Env` source and an in-memory source with identical results.

**Acceptance Scenarios**:

1. **Given** a typed `Flags` struct with defaults, **When** no source sets a flag, **Then** the default applies and `FlagStore::snapshot()` returns it.
2. **Given** `FLAG_NEW_CHECKOUT=true` and the `Env` source, **When** the store loads, **Then** `snapshot().new_checkout` is true.
3. **Given** the `File` source with `watch`, **When** the file changes to an invalid document, **Then** the previous snapshot is retained and a `warn` is logged; a subsequent valid write is applied.
4. **Given** a scope override provider that returns `new_checkout = false` for household `h-1`, **When** `store.for_scope(&scope)` is called, **Then** the merged snapshot has it false while the global snapshot is unchanged.
5. **Given** a handler with `Flags<MyFlags>` extractor, **When** called, **Then** it receives the snapshot current at request start (consistent for the whole request).

---

### User Story 5 - Developer explores the API with GraphiQL in dev only (Priority: P3)

A developer runs the service locally with `GRAPHQL_PLAYGROUND=true` and gets GraphiQL at `GET /graphql` with the WS endpoint prefilled; in production the same path answers 404 (or 405 for GET) so nothing is exposed.

**Why this priority**: Convenience; cheap once US1 exists.

**Independent Test**: `oneshot GET /graphql` returns HTML when the toggle is on and 405 when off.

**Acceptance Scenarios**:

1. **Given** `GRAPHQL_PLAYGROUND=true`, **When** `GET /graphql` arrives, **Then** GraphiQL HTML is served with the subscription endpoint set.
2. **Given** the toggle off, **When** `GET /graphql` arrives, **Then** the response is 405 with `Allow: POST`.

---

### Edge Cases

- `GRAPHQL_MAX_DEPTH=0` or non-numeric: startup fails with a config error (002 exit code), not a silently unlimited schema.
- Request has no `RequestId` extension (handler mounted without 005 layers): `requestId` is omitted from extensions, never fabricated.
- A batch of operations in one POST: each operation gets its own `RequestCache`; the `RequestId` is shared.
- WS `connection_init` never arrives: the connection is closed after the async-graphql default init timeout; the hook is never called.
- SDL comparison where only a directive argument changed (e.g. `@deprecated(reason)`): ignored by normalisation by design; documented so contributors do not rely on the contract test for deprecation notices.
- Bless variable set in CI: the test helper refuses when `CI=true` is also set and fails with a message, so a blessed file cannot be written and forgotten in a pipeline.
- Flags file deleted while watching: last snapshot retained, `warn` logged once, watcher re-arms when the file reappears.
- Two `FlagStore`s for the same struct in one process: allowed; each is independent, and the extractor uses the one placed in router state.
- A flag is read in a hot loop: `snapshot()` is an `ArcSwap` load, no lock, no allocation.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-graphql-axum` MUST export `GraphqlApp::builder(schema_builder)` with `.limits(GraphqlLimits)`, `.introspection(bool)`, `.playground(bool)`, `.request_context(impl RequestContext)`, `.on_connection_init(hook)`, `.path("/graphql")`, and `.finish() -> Router<S>`; `GraphqlLimits::from_env()` MUST read `GRAPHQL_MAX_DEPTH` (default 12) and `GRAPHQL_MAX_COMPLEXITY` (default 1000) via 002 and reject values of 0 or unparsable input.
- **FR-002**: Introspection MUST be disabled unless `GRAPHQL_INTROSPECTION=true`; `#[cfg(debug_assertions)]` builds MAY default it on. GraphiQL MUST be served at `GET <path>` only when `GRAPHQL_PLAYGROUND=true`; otherwise GET returns 405 `Allow: POST`.
- **FR-003**: `RequestContext` MUST be a trait `fn extend(&self, parts: &http::request::Parts, req: async_graphql::Request) -> async_graphql::Request` (plus an async variant behind `impl Future + Send`) called for every HTTP operation and every WS operation; the default implementation inserts `RequestId` (005) and a fresh `RequestCache` (a `TypeMap` scoped to the operation), following nats-map.
- **FR-004**: The POST handler MUST accept `application/json` and `multipart/form-data` (uploads behind an `upload` feature) and MUST execute the schema inside `tokio::task::spawn` so a slow resolver does not hold the connection task (finops).
- **FR-005**: The WebSocket handler MUST use `GraphQLProtocol` negotiation over `ALL_WEBSOCKET_PROTOCOLS`, call the `on_connection_init` hook with the payload (`async fn(serde_json::Value) -> Result<Data, ConnectionInitError>`), close with 4403 and the error reason on rejection, and merge returned `Data` into every operation (viki).
- **FR-006**: Error mapping MUST implement `async_graphql::ErrorExtensions` for `mbr-errors::ApiError` (003): `extensions.code` from the error code, `extensions.requestId` when present; any error not originating from `ApiError` MUST be rewritten to message "internal error", `code: "INTERNAL"`, with the original logged at `error` with the request id (finops). Depth/complexity rejections MUST carry `code: "QUERY_TOO_DEEP"` / `"QUERY_TOO_COMPLEX"`.
- **FR-007**: `mbr-graphql-axum::export` MUST provide `ExportSchemaArgs` (clap, `--out <path>`, default stdout) and `run_export(schema_sdl: &str, args)`; services add it as an `export-schema` subcommand that exits before binding a listener (nats-map/viki/bopomofo).
- **FR-008**: `mbr-graphql-axum::contract` MUST provide `bless_or_assert(path, actual_sdl, env_var)` that writes the file when `env_var` is `1`/`true` and `CI` is not set, otherwise asserts with `assert_sdl_matches`; and `assert_sdl_matches(expected, actual)` that parses both with `async_graphql_parser`, normalises by sorting definitions, fields, arguments, enum values and union members, dropping descriptions and directives, and reports a readable diff on mismatch (nats-map `sdl_matches.rs`). This module MUST compile on `wasm32-unknown-unknown` with no axum dependency (behind a `contract` feature usable from a build script).
- **FR-009**: `mbr-graphql-axum::build` MUST provide `sdl_hash(path) -> String` (SHA-256 hex of the normalised SDL) for `build.rs`, emitting `cargo:rustc-env=CONTRACT_SDL_HASH=<hex>` and `cargo:rerun-if-changed=<path>`; the hash algorithm MUST match `packages/contracts` `contract-hash` in 012 byte for byte.
- **FR-010**: `mbr-graphql-axum` MUST expose a `/graphql/schema-hash` route helper returning `CONTRACT_SDL_HASH` as `text/plain` for `mbr-health`-style schema probes (viki `/health/schema`), opt-in via the builder.
- **FR-011**: `mbr-graphql-axum` MUST depend on `mbr-errors` and optionally `mbr-flags` (feature `flags`, inserting `FlagsSnapshot<F>` into request data when a `FlagStore<F>` is in router state); cargo features MUST only gate adapters (`upload`, `contract`, `flags`), never limits or toggles.
- **FR-012**: `mbr-flags` MUST export `FlagStore<F: Flags>` holding `ArcSwap<F>` with `snapshot() -> Arc<F>`, `reload()`, and `subscribe() -> watch::Receiver<Arc<F>>`; `Flags` MUST be a trait (`Default + DeserializeOwned + Serialize + Send + Sync + 'static`) with a derive-free `impl_flags!` helper and documented `#[serde(default)]` convention so any struct is a flags struct (nats-map `flags.rs`).
- **FR-013**: `FlagsSource` MUST be a trait `async fn load(&self) -> Result<Partial, FlagsError>` plus an optional `fn changes(&self) -> Option<BoxStream<()>>`; sources MUST compose in order (later wins) via `FlagStore::builder().source(a).source(b).finish()`.
- **FR-014**: `mbr-flags` MUST ship `EnvSource` (prefix default `FLAG_`, `SCREAMING_SNAKE` → `snake_case`, booleans `true/false/1/0`, overrides via 002 env lookup so it is testable with an injected map), `MemSource` (the in-memory adapter and test reference, mutable through `MemSource::set`), and `FileSource` (TOML or JSON by extension) with change notifications behind the `watch` feature using `notify`; a failed reload MUST keep the previous snapshot and log `warn`.
- **FR-015**: `mbr-flags` MUST provide a `ScopeOverrides<F, S>` hook: a trait `fn overrides(&self, scope: &S) -> Option<Partial>` so `store.for_scope(&scope) -> Arc<F>` merges per-scope values over the global snapshot without mutating it (finops per-household); the default implementation returns `None`.
- **FR-016**: `mbr-flags` MUST provide an axum extractor `Flags<F>` (reads the `FlagStore<F>` from state via `FromRef`, snapshots once at extraction) and a `FlagsLayer` that inserts the snapshot into request extensions so 005 layers and GraphQL context see the same value for one request.
- **FR-017**: `mbr-flags` MUST emit a `tracing` event `flags.reloaded` with the changed field names (not values, which may be sensitive) on every applied reload, and a `flags.reload_failed` warning on failure.
- **FR-018**: Both crates MUST ship `llms.md`, a doctest-compiled wiring example, `#![forbid(unsafe_code)]`, and `thiserror` `#[non_exhaustive]` enums (`GraphqlError`, `ContractError`, `FlagsError`); `mbr-flags` core MUST NOT depend on axum (axum glue behind an `axum` feature) so a CLI or job runner can use the same store.
- **FR-019**: `apps/example-service` MUST gain a minimal schema (one query, one mutation, one subscription), the `export-schema` subcommand, a contract test against `packages/contracts/schema.graphql` with `EXAMPLE_SCHEMA_BLESS`, a `build.rs` using `sdl_hash`, and one flag read in a resolver and a handler.

### Key Entities

- **GraphqlApp**: builder that owns the hardened schema and produces the axum router for POST, WS and optional GraphiQL.
- **RequestContext**: the hook turning HTTP/WS request parts into per-operation GraphQL data; the only place apps inject principals, caches or scopes.
- **ContractSdl**: the committed SDL file, its normalised form, and its hash; shared with 012's TS contract package.
- **FlagStore / Flags snapshot**: lock-free current value of a typed flags struct, replaced wholesale on reload; consumers hold an `Arc` for the duration of one request.
- **FlagsSource**: a place flags come from (env, file, memory); ordered composition with later sources winning.
- **ScopeOverrides**: per-tenant/household adjustments layered over the global snapshot at read time.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Migrating nats-map's GraphQL handler, flags module and `sdl_matches.rs` to these crates deletes those files and changes no resolver code.
- **SC-002**: 100% of GraphQL error responses from the example service carry `extensions.code`, and 0% contain a message from an unclassified error, verified by a fuzz-style test that injects random `anyhow` errors.
- **SC-003**: A schema change that is not blessed fails `cargo test` locally and in CI; a blessed change updates `CONTRACT_SDL_HASH` so the 012 codegen check fails until regenerated — one end-to-end CI run demonstrates both.
- **SC-004**: `FlagStore::snapshot()` costs under 20 ns on the example service's benchmark (an `ArcSwap` load) and a file change is reflected within one watcher event with no polling.
- **SC-005**: The depth/complexity limits, introspection and playground toggles are reachable only through env/config; `grep -r 'cfg(feature' crates/mbr-flags crates/mbr-graphql-axum` shows only `upload`, `contract`, `flags`, `watch`, `axum`.
- **SC-006**: `mbr-graphql-axum/contract` and `mbr-flags` (without `axum`/`watch`) build for `wasm32-unknown-unknown` in CI.

## Assumptions

- `async-graphql` 7.x with its axum integration crate is the GraphQL engine; schema types themselves live in each app's WASM-compatible schema crate per the constitution, not in this feature.
- 003 defines `ApiError { status, code, message }` and `RequestId` is produced by 005's request-id layer; this spec maps them, it does not define them.
- The SDL hash algorithm and the `CONTRACT_SDL_HASH` name are the contract with 012 (`packages/contracts`); 012 owns the TS codegen and CI check that consumes it.
- Scope overrides are a hook; persistence of overrides (finops sealed records, bopomofo Mongo) stays in the adopting app or a later adapter crate (`mbr-flags-postgres`) if two repos need it.
- The example service's bless variable prefix is `EXAMPLE_`; adopters choose their own prefix (`<PREFIX>_SCHEMA_BLESS`).
- Rate limiting of GraphQL operations is provided by 005's `RateLimitLayer`; per-operation cost accounting beyond complexity limits is out of scope.
