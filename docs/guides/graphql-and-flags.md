# GraphQL and runtime flags

`mbr-graphql-axum` serves an async-graphql schema on axum with limits, error codes and
subscriptions already decided. `mbr-flags` gives a service typed flags that change without a
redeploy. They work alone; together, one flags snapshot reaches both REST handlers and
resolvers. The [`example-service`](../../apps/example-service) wires both.

- [Serving a schema](#serving-a-schema)
- [Environment](#environment)
- [Adding flags](#adding-flags)
- [Flags in resolvers](#flags-in-resolvers)
- [The schema contract](#the-schema-contract)
- [Migrating from hand-written code](#migrating-from-hand-written-code)

## Serving a schema

```rust
use mbr_graphql_axum::{GraphqlApp, GraphqlLimits};

let app = GraphqlApp::builder(Schema::build(Query, Mutation, Subscription))
    .limits(GraphqlLimits::from_env()?)
    .finish()?;
let router = Router::new().merge(app.router());   // /graphql: POST, GET, WebSocket
```

What you get without asking:

- Depth (12) and complexity (1000) limits. There is no "unlimited"; raise the number.
- Introspection off in release builds. `GraphiQL` off unless `GRAPHQL_PLAYGROUND=true`.
- Every error has an upper-case `extensions.code`. Errors you did not classify reach clients as
  `"internal error"` / `INTERNAL` and are logged once with the real message.
- WebSocket subscriptions over `graphql-transport-ws` and the legacy `graphql-ws`. Check the
  `connection_init` payload with `.on_connection_init(hook)`; a rejection closes with `4403`.
- Request id and principal copied into each operation through `RequestContext`.

## Environment

| Variable | Default | Meaning |
|---|---|---|
| `GRAPHQL_MAX_DEPTH` | `12` | Maximum selection depth |
| `GRAPHQL_MAX_COMPLEXITY` | `1000` | Maximum complexity |
| `GRAPHQL_INTROSPECTION` | on in debug, off in release | Allow `__schema` / `__type` |
| `GRAPHQL_PLAYGROUND` | `false` | Serve `GraphiQL` to browsers on `GET /graphql` |
| `FLAG_<NAME>` | unset | One flag, e.g. `FLAG_NEW_CHECKOUT=true` |
| `FLAGS_FILE` | unset | Example-service convention: a TOML or JSON flags file, watched for changes |

## Adding flags

1. Write a struct with `#[serde(default)]` and a `Default` impl that is safe in production,
   then `mbr_flags::impl_flags!(MyFlags);`.
2. Build the store. Sources later in the list win per flag:

   ```rust
   let mut builder = FlagStore::<MyFlags>::builder();
   if let Some(path) = std::env::var_os("FLAGS_FILE") {
       builder = builder.source(FileSource::new(path));   // with `watch`, edits apply live
   }
   let flags = builder.source(EnvSource::for_flags::<MyFlags>()).finish().await?;
   ```
3. Add `FlagsLayer::new(flags.clone())` to the router and take `FlagsSnapshot<MyFlags>` in
   handlers. Each request sees one snapshot, even if the file changes mid-request.

A reload that fails (bad TOML, a value of the wrong type) keeps the previous flags and logs one
`warn`. A bad file at startup is an error, so a broken deploy fails fast.

## Flags in resolvers

Enable the `flags` feature and pass the store to the builder:

```rust
GraphqlApp::builder(schema).flags(flags.clone()).finish()?
```

Resolvers read `ctx.data::<FlagsSnapshot<MyFlags>>()?`. When `FlagsLayer` ran, the resolver
gets the same snapshot as the rest of the request.

## The schema contract

The committed SDL (`packages/contracts/schema.graphql`) is the contract shared by the server
and the TypeScript client. Three checks keep it honest:

1. **Drift test.** A test calls
   `contract::bless_or_assert("../../packages/contracts/schema.graphql", &sdl(), "EXAMPLE_SCHEMA_BLESS")`.
   On drift it fails with a `-`/`+` diff of canonical lines.
2. **Build hash.** `build.rs` calls `mbr_graphql_axum::build::sdl_hash(path)`, which sets
   `CONTRACT_SDL_HASH`. Pass it to `.schema_hash(env!("CONTRACT_SDL_HASH"))` and the server
   answers `GET /graphql/schema-hash` and adds `X-Contract-Hash` to responses. A client compares
   it with its own hash to detect a stale bundle.
3. **WASM.** The `contract` feature has no axum dependency (`make wasm-check`).

Changing the schema on purpose:

```sh
make schema-bless    # rewrites the committed SDL from the code (refused when CI is set)
make schema-check    # what CI runs
git diff packages/contracts/schema.graphql
```

Or write the file directly with the binary: `example-service export-schema --out packages/contracts/schema.graphql`.

The comparison is on a canonical form: order, whitespace, descriptions and directives are
ignored. **`@deprecated` is a directive, so deprecating a field does not change the hash or fail
the drift test.** Names, types, nullability, arguments and defaults all count. The rules are in
[`specs/010-graphql-flags/contracts/schema-export.md`](../../specs/010-graphql-flags/contracts/schema-export.md).

## Migrating from hand-written code

From a service like `nats-map`:

| Hand-written | Replace with |
|---|---|
| `graphql_post` / `graphql_ws` handlers over `async-graphql-axum` | `GraphqlApp::builder(schema)...router()` |
| Per-request `Data` with the principal | `RequestContext` (`DefaultContext` copies the request id and principal) |
| `tests/sdl_matches.rs` comparing parsed definitions | one `bless_or_assert` call |
| A `flags.rs` with `RwLock<Flags>` and a reload task | `FlagStore<F>` with `FileSource` and the `watch` feature |
| Limits and introspection set in code | `GRAPHQL_*` environment variables |

Delete the old handler and test once the new drift test passes against the same committed SDL.
