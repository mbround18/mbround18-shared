# Quickstart: GraphQL + runtime flags

```toml
# Cargo.toml  (build-dep: default-features = false, features = ["contract"])
mbr-graphql-axum = { workspace = true, features = ["flags"] }
mbr-flags        = { workspace = true, features = ["axum", "watch"] }
```

```rust
// build.rs
fn main() { if let Err(e) = mbr_graphql_axum::build::sdl_hash("../../packages/contracts/schema.graphql") { eprintln!("{e}"); std::process::exit(1); } }

// main.rs (export-schema branch runs before any listener bind)
let flags = FlagStore::<MyFlags>::builder()
    .source(FileSource::new("flags.toml")).source(EnvSource::for_flags::<MyFlags>()).finish().await?;
let gql = GraphqlApp::builder(Schema::build(Query, Mutation, Subscription))
    .request_context(MyContext).on_connection_init(my_ws_auth)
    .schema_hash(env!("CONTRACT_SDL_HASH")).flags::<MyFlags>().finish()?;
if let Some(Command::ExportSchema(args)) = cli.command { return run_export(&gql.sdl(), &args).map_err(Into::into); }
let router = Router::new().merge(gql.router()).layer(FlagsLayer::<MyFlags>::new()).with_state(AppState { flags });
serve(listener, Hardening::from_env()?.apply(router), shutdown_signal()).await?;
```

Verify: `make test` (contract test fails on SDL drift) → `EXAMPLE_SCHEMA_BLESS=1 make schema-check` to accept → `make wasm-check`.
Operate: `GRAPHQL_MAX_DEPTH=12 GRAPHQL_MAX_COMPLEXITY=1000 GRAPHQL_INTROSPECTION=false GRAPHQL_PLAYGROUND=false FLAG_NEW_CHECKOUT=true`.
