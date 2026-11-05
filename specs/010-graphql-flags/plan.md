# Implementation Plan: GraphQL Axum Integration and Runtime Feature Flags

**Branch**: `010-graphql-flags` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/010-graphql-flags/spec.md`

## Summary

Two crates. `mbr-graphql-axum` wraps an `async-graphql` 7 `SchemaBuilder` in `GraphqlApp::builder()` that applies depth/complexity limits and the introspection/GraphiQL toggles from env, mounts POST and WebSocket handlers on axum 0.8, runs an app-supplied `RequestContext` hook for every operation (HTTP and WS), hands the WS `connection_init` payload to an async auth hook, classifies every error into a stable `code` + `requestId` extension, and ships an `export-schema` clap subcommand, a bless-or-assert contract test helper and an `sdl_hash` build-script helper whose canonical form and SHA-256 are the byte-for-byte contract with 012's `packages/contracts`. `mbr-flags` holds a typed flags struct in an `ArcSwap` snapshot fed by ordered `FlagsSource`s (env, file, memory), hot-reloads files behind a `watch` feature, layers per-scope overrides at read time, and exposes the snapshot to axum handlers (extractor + layer) and GraphQL resolvers (request data). The example service gains a three-root schema, the subcommand, the contract test, a `build.rs` and one flag read on each path.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (`rust-toolchain.toml` from 001); `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests.

**Primary Dependencies**: `async-graphql` 7 (`limit_depth`, `limit_complexity`, `disable_introspection`, `http::WebSocket`, `ErrorExtensions`), `async-graphql-axum` 7 (`GraphQLRequest`, `GraphQLBatchRequest`, `GraphQLProtocol`, `GraphQLWebSocket`), `async-graphql-parser` 7 (SDL parse for the `contract` feature), `axum` 0.8 + `tower` 0.5 (handlers, `FromRequestParts`, `FromRef`), `arc-swap` 1 (`FlagStore`), `tokio` (`task::spawn`, `sync::watch`), `notify` 8 (optional, `watch` feature), `serde` / `serde_json` / `toml` (flags partials and file source), `sha2` 0.10 (SDL hash), `similar` (normalised SDL diff), `clap` 4 (`ExportSchemaArgs`), `tracing`. Workspace crates: `mbr-errors` (003, feature `graphql`), `mbr-config` (002, `Lookup`/`Resolver`, `StartError`), `mbr-server` request-id type (005, `RequestId`), `mbr-testkit-http` (003, dev). Dev: `tokio-tungstenite` (WS client), `tempfile`.

**Storage**: N/A (flags file is read-only input; persistence of scope overrides stays in adopters).

**Testing**: `cargo test --workspace --locked --all-features`; `oneshot`/`send_json` suites via `mbr-testkit-http` for POST, limits, errors, playground; `spawn()` real-port test for WS; `capture_logs()` for log-and-hide assertions; `tempfile` + `notify` for the file-watch test awaiting `subscribe().changed()` (no sleeps); contract-test fixture SDLs under `tests/fixtures/`; `cargo build --target wasm32-unknown-unknown` for `mbr-graphql-axum --no-default-features --features contract` and `mbr-flags --no-default-features` in CI.

**Target Platform**: Linux x86_64 servers (handlers); `wasm32-unknown-unknown` for the `contract` module and `mbr-flags` core.

**Project Type**: Library crates in `crates/*` plus changes to the thin `apps/example-service` binary and the committed `packages/contracts/schema.graphql`.

**Performance Goals**: `FlagStore::snapshot()` < 20 ns (one `ArcSwap::load_full`); request-context overhead per operation is one `TypeMap` allocation; depth/complexity checks are async-graphql's own validation pass.

**Constraints**: Features gate only adapters (`axum`, `upload`, `contract`, `flags`, `watch`); every limit and toggle is env/builder config (FR-011, SC-005). Introspection and GraphiQL off unless opted in. Internal error messages never reach a response. No polling in the watcher. `contract` module and `mbr-flags` core have no axum/tokio-net dependency.

**Scale/Scope**: 2 crates, ~14 source modules, ~12 integration test files, 4 example-service files, 1 Makefile target pair, 1 CI job; adopters are the five sibling repos named in the spec.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-flags` core (store, sources, scope hook) has no axum; axum glue is the `axum` feature; `MemSource` is the in-memory adapter and the reference for `testkit::assert_source_contract`. `mbr-graphql-axum` is itself an adapter (Axum/Tower glue) over async-graphql; its transport-free parts (`contract`, `build`, `export`) are feature-gated so a build script or wasm crate uses them without axum. See Complexity Tracking for why `contract` is a feature, not a crate. |
| II. Adoptable in one line | PASS | `GraphqlApp::builder(schema).finish()` and `FlagStore::<F>::builder().source(EnvSource::for_flags::<F>()).finish()` work with env defaults; both crates ship `llms.md`, README and a doctest wiring example; `CHANGELOG.md` entry. |
| III. Modern Rust, strictly linted | PASS | Edition 2024, MSRV 1.99.1, `forbid(unsafe_code)`, `#[non_exhaustive]` `GraphqlError` / `ContractError` / `FlagsError` with `Result<T>` aliases, RPITIT traits (`RequestContext`, `FlagsSource`, `ScopeOverrides`) with `dyn` wrappers only at the `Arc<dyn _>` boundary inside the builders. Runtime toggles are env/config, never cargo features. |
| IV. Test-first & deterministic | PASS | Tests written before implementation per story; `MemSource` + injected `Lookup` map keep source tests off the process env; WS and watch tests await channels, never sleep; the only filesystem use is a `tempfile` dir for `FileSource` and the bless test. `mbr-flags::testkit` exports `assert_source_contract` run against all three sources. |
| V. Observability & operability | PASS | `flags.reloaded` (field names only) / `flags.reload_failed` events; GraphQL internal errors logged at `error` with `request_id`; `graphql.execute` span per operation with `graphql.operation.name`/`type`; `/graphql/schema-hash` probe helper; all knobs via `GRAPHQL_*` / `FLAG_*` env with startup failure mapped to 002 exit code 2. |
| Workspace layout | PASS | `crates/mbr-graphql-axum`, `crates/mbr-flags`; example wiring in `apps/example-service`; SDL under `packages/contracts/`. |

Post-design re-check: one justified deviation (feature-gated axum inside a crate named `-axum`), recorded below.

## Phase 0: Research

See [research.md](research.md). Decisions: limits 12/1000 with env + builder override and fail-fast on 0/unparsable (R1); introspection off unless `GRAPHQL_INTROSPECTION=true`, debug builds default on, GraphiQL strictly opt-in (R2); WS `connection_init` hook with 4403 close rewrite (R3); `RequestContext` RPITIT trait with `DefaultContext` and a per-operation `RequestCache` (R4); `export-schema` subcommand + `<PREFIX>_SCHEMA_BLESS` + `CI` guard (R5); canonical "fact line" SDL normalisation and SHA-256 hash shared with 012 (R6); error ownership split with 003 and SCREAMING_SNAKE codes (R7); `ArcSwap` snapshot, merge-by-JSON, `watch` channel (R8); source precedence and reload (R9); `notify` file watching on the parent directory (R10); feature layout (R11); test strategy (R12).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `GraphqlApp`/`GraphqlAppBuilder`, `GraphqlLimits`, `RequestContext`/`DefaultContext`/`RequestCache`, `ConnectionInitHook`/`ConnectionInitError`, `ContractSdl` (canonical form), `FlagStore`/`FlagStoreBuilder`, `Flags`, `Partial`, `FlagValue`, `FlagsSource` (+ `EnvSource`, `FileSource`, `MemSource`), `ScopeOverrides`, `FlagsSnapshot`, `Flags<F>` extractor, `FlagsLayer`; error enums `GraphqlError`, `ContractError`, `FlagsError`.

### Contracts

- [contracts/graphql-handlers.md](contracts/graphql-handlers.md): routes, methods, protocols, request limits, error JSON shape and codes, headers.
- [contracts/request-context.md](contracts/request-context.md): the `RequestContext` and `on_connection_init` hooks, what is inserted by default, ordering with 005/006 layers.
- [contracts/schema-export.md](contracts/schema-export.md): SDL file location and format, canonical normalisation, hash algorithm, `export-schema` subcommand, bless variable, Makefile `schema-check`/`schema-bless`.
- [contracts/flags.md](contracts/flags.md): `FLAG_<NAME>` env naming and value parsing, file format, source precedence, reload and watch semantics, tracing events.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/010-graphql-flags/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── graphql-handlers.md
│   ├── request-context.md
│   ├── schema-export.md
│   └── flags.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/mbr-graphql-axum/
├── Cargo.toml                 # features: default=["axum"], axum, upload, contract, flags
├── README.md
├── llms.md                    # six sections per 001 contract
├── src/
│   ├── lib.rs                 # forbid(unsafe_code), doc wiring example (doctest), re-exports
│   ├── error.rs               # GraphqlError (#[non_exhaustive]), Result<T>
│   ├── limits.rs              # GraphqlLimits { max_depth, max_complexity }, from_env(lookup)
│   ├── toggles.rs             # Introspection / Playground resolution from env + builder
│   ├── app.rs                 # GraphqlApp, GraphqlAppBuilder, finish() -> Router<S>
│   ├── context.rs             # RequestContext trait, DefaultContext, RequestCache, DynRequestContext
│   ├── classify.rs            # error post-pass: ApiError codes, INTERNAL rewrite, QUERY_TOO_DEEP/COMPLEX, requestId
│   ├── handlers/
│   │   ├── mod.rs
│   │   ├── post.rs            # POST: json | multipart(upload), batch, spawn(execute)
│   │   ├── ws.rs              # GET upgrade: GraphQLProtocol, on_connection_init, 4403 rewrite
│   │   ├── playground.rs      # GET: GraphiQL when enabled, else 405 Allow: POST
│   │   └── schema_hash.rs     # GET <path>/schema-hash text/plain; X-Contract-Hash header layer
│   ├── export.rs              # ExportSchemaArgs (clap), run_export
│   ├── contract.rs            # [contract] canonicalise, assert_sdl_matches, bless_or_assert, ContractError
│   ├── build.rs               # [contract] sdl_hash(path) for build scripts (cargo:rustc-env / rerun-if-changed)
│   └── flags.rs               # [flags] insert FlagsSnapshot<F> into request data from router state
└── tests/
    ├── support/mod.rs         # fixture schema (Query/Mutation/Subscription, nested type, failing resolvers)
    ├── fixtures/
    │   ├── base.graphql
    │   ├── reordered.graphql  # same contract, fields/types reordered, descriptions added
    │   └── renamed.graphql    # one field renamed -> must fail
    ├── limits.rs
    ├── toggles.rs
    ├── context.rs
    ├── errors.rs
    ├── ws.rs
    ├── playground.rs
    ├── export.rs
    ├── contract.rs
    ├── build_hash.rs
    └── flags_injection.rs

crates/mbr-flags/
├── Cargo.toml                 # features: default=[], axum, watch
├── README.md
├── llms.md
├── src/
│   ├── lib.rs                 # forbid(unsafe_code), doc wiring example, re-exports
│   ├── error.rs               # FlagsError (#[non_exhaustive]), Result<T>
│   ├── flags.rs               # Flags trait, impl_flags!, Partial, FlagValue, merge(), field_names()
│   ├── store.rs               # FlagStore<F>, FlagStoreBuilder, snapshot/reload/subscribe/for_scope, watch task
│   ├── scope.rs               # ScopeOverrides<F, S> trait, NoOverrides
│   ├── source/
│   │   ├── mod.rs             # FlagsSource trait, BoxSource
│   │   ├── env.rs             # EnvSource (prefix FLAG_, Lookup from 002)
│   │   ├── mem.rs             # MemSource (reference adapter; set/clear)
│   │   └── file.rs            # FileSource (TOML|JSON by extension); [watch] changes() via notify
│   ├── axum.rs                # [axum] Flags<F> extractor, FlagsLayer, FlagsSnapshot<F>
│   └── testkit.rs             # assert_source_contract(source, mutate) conformance helper
└── tests/
    ├── store.rs
    ├── sources.rs
    ├── watch.rs
    ├── scope.rs
    └── axum.rs

apps/example-service/
├── Cargo.toml                 # + mbr-graphql-axum (flags), mbr-flags (axum, watch); build-dep mbr-graphql-axum (contract, no default)
├── build.rs                   # sdl_hash("../../packages/contracts/schema.graphql")
├── llms.md                    # updated wiring snippet
├── src/
│   ├── main.rs                # export-schema subcommand branch before listener bind
│   ├── schema/
│   │   ├── mod.rs             # build_schema(), sdl()
│   │   ├── query.rs           # one query reading a flag
│   │   ├── mutation.rs
│   │   └── subscription.rs
│   └── flags.rs               # ExampleFlags { new_checkout: bool, greeting: String }
└── tests/
    └── schema_contract.rs     # bless_or_assert(".../schema.graphql", sdl(), "EXAMPLE_SCHEMA_BLESS")

packages/contracts/
└── schema.graphql             # committed SDL (written by export-schema / bless)

Makefile                       # + schema-check, schema-bless, wasm-check
.github/workflows/ci.yml       # + wasm job (wasm-check); schema-check inside test
templates/ci.yml               # mirrored
CHANGELOG.md                   # Unreleased: mbr-graphql-axum, mbr-flags
```

**Structure Decision**: Two library crates under `crates/`, each a single crate with feature-gated adapters rather than core/adapter crate pairs: the only "vendor" in play is axum, and the constitution's adapter rule is met by features (`axum` in both crates) with the transport-free parts (`contract`, `build`, flags core) buildable for wasm32. The example service is the reference wiring and the contract-test host; the committed SDL lives where 012 expects it.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| `mbr-graphql-axum` makes its own `axum` dependency optional (`default = ["axum"]`) so `--no-default-features --features contract` builds on wasm32 and in `build.rs` | FR-008/FR-009 require the contract/hash helpers in build scripts and wasm crates without pulling axum/tokio; FR-010 and 012 need the same crate to own hash + handlers so the algorithm cannot drift | A third crate `mbr-graphql-contract` would be the "clean" split, but the constitution asks for a documented reason before adding a crate and 012's `mbr-contract-kit` already re-exports these helpers; one crate with a feature is the smaller valid solution. Revisit if a second consumer needs the contract module without `async-graphql-parser` |
| GraphQL `code` values are SCREAMING_SNAKE (`NOT_FOUND`, `INTERNAL`) while 003's `ApiError.code` is lower_snake (`not_found`, `internal`) | Spec 010 acceptance scenarios and the sibling repos (finops, bopomofo) use uppercase GraphQL codes; HTTP bodies keep 003's form | Changing 003 is out of this feature's scope; `classify` upper-cases at the GraphQL boundary and the plan recommends amending 003 FR-006 so the transform happens at source (see research R7) |
