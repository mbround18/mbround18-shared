## Purpose
async-graphql on axum with hardened defaults. `GraphqlApp::builder(schema)` mounts `POST`/`GET <path>` (batch requests, executed on a spawned task; `POST` takes only `application/json` or `application/*+json`, else 415), WebSocket subscriptions (`graphql-transport-ws` and `graphql-ws`, with a `connection_init` hook; a rejection closes with `4403`), optional `GraphiQL`, and `<path>/schema-hash`. Depth and complexity limits are always on. Introspection is off in release builds. Every error carries an upper-case `extensions.code`; unclassified errors become `"internal error"` / `INTERNAL` and are logged once. `RequestContext` copies request data (request id, principal, flags) into each operation. Feature `contract` adds the canonical SDL, drift assertions and a build-time hash with no axum dependency, so it compiles to wasm.

## When not to use
- Do not use for REST endpoints; mount those on the same `Router` with plain axum.
- Do not turn introspection or `GraphiQL` on in production through code; use `GRAPHQL_INTROSPECTION` / `GRAPHQL_PLAYGROUND` per environment.
- Do not hand-compare SDL strings in tests; use `contract::assert_sdl_matches` or `bless_or_assert`, which ignore ordering and formatting.
- Do not depend on the `axum` feature from a wasm crate; use `default-features = false, features = ["contract"]`.

## Features
- `axum` (default): `GraphqlApp`, `GraphqlAppBuilder` (`.limits()`, `.introspection()`, `.playground()`, `.path()`, `.request_context()`, `.on_connection_init()`, `.schema_hash()`, `.lookup()`, `.finish()`), `GraphqlLimits`, `RequestContext` / `DefaultContext` / `RequestCache`, `ConnectionInitHook` / `AcceptAll` / `ConnectionInitError`, `export::{ExportSchemaArgs, run_export, run_export_to}`, `X_CONTRACT_HASH`.
- `upload` (implies `axum`): multipart uploads via `.upload(MultipartOptions)`. Requests must carry `apollo-require-preflight` or `x-requested-with` (CSRF), else 400.
- `flags` (implies `axum`): `.flags(Arc<FlagStore<F>>)` puts one `FlagsSnapshot<F>` in each operation's data (the request's own snapshot when `FlagsLayer` already set one).
- `contract`: `contract::{CanonicalSdl, assert_sdl_matches, bless_or_assert, bless_or_assert_with, ContractError}` and `build::{sdl_hash, sdl_hash_to}` for `build.rs` (`CONTRACT_SDL_HASH`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `GRAPHQL_MAX_DEPTH` | `12` | Maximum selection depth; `0` or non-numeric is a config error |
| `GRAPHQL_MAX_COMPLEXITY` | `1000` | Maximum query complexity |
| `GRAPHQL_INTROSPECTION` | `true` in debug, `false` in release | Allow `__schema` / `__type` |
| `GRAPHQL_PLAYGROUND` | `false` | Serve `GraphiQL` on `GET <path>` for browsers |
| `CI` | unset | When set, `bless_or_assert` refuses to rewrite the committed SDL |

## Wiring example
```rust
// build.rs: hash the committed SDL into the binary.
fn main() { mbr_graphql_axum::build::sdl_hash("../../packages/contracts/schema.graphql").unwrap(); }

// main.rs
pub fn router(flags: Arc<FlagStore<MyFlags>>) -> Result<axum::Router, GraphqlError> {
    Ok(GraphqlApp::builder(Schema::build(Query, Mutation, Subscription))
        .limits(GraphqlLimits::from_env()?)
        .schema_hash(env!("CONTRACT_SDL_HASH"))   // GET /graphql/schema-hash + X-Contract-Hash
        .flags(flags)                              // feature "flags"
        .finish()?
        .router())
}

// `my-service export-schema --out packages/contracts/schema.graphql`
#[derive(clap::Subcommand)] enum Command { Serve, ExportSchema(mbr_graphql_axum::export::ExportSchemaArgs) }
// Command::ExportSchema(args) => run_export(&schema().sdl(), &args)?,
```

## Test adapter
Build the schema once in a test and call `contract::bless_or_assert(path, &sdl, "MY_SCHEMA_BLESS")`: it fails with a `-`/`+` line diff on drift and rewrites the file when the variable is set (refused under `CI`). `bless_or_assert_with(path, sdl, var, &HashMap)` takes the `mbr-config` `Lookup` seam so tests never touch the process env. Drive the router with `tower::ServiceExt::oneshot`; put request data (request id, principal) into extensions with a small layer before the router, as `tests/support` does with `inject`. `.lookup(HashMap)` feeds `GRAPHQL_*` without the process env.
