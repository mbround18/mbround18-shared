# mbr-graphql-axum

async-graphql on axum with hardened defaults, plus a schema contract that keeps a committed
SDL file, the server and the TypeScript client in step.

```toml
[dependencies]
mbr-graphql-axum = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2" }
```

## What is in the box

- `GraphqlApp::builder(schema)...finish()?.router()`: `POST`/`GET`, WebSocket subscriptions
  with a `connection_init` hook, optional `GraphiQL`.
- `POST` accepts only `application/json` (or `application/*+json`) bodies; anything else is
  415, so a cross-site `text/plain` form post never runs. Multipart uploads also need an
  `apollo-require-preflight` or `x-requested-with` header (else 400).
- Depth and complexity limits (`GRAPHQL_MAX_DEPTH`, `GRAPHQL_MAX_COMPLEXITY`) that cannot be
  switched off. Introspection is off in release builds unless `GRAPHQL_INTROSPECTION=true`.
- Errors always carry an upper-case `extensions.code`; anything unclassified is masked as
  `INTERNAL` and logged once.
- `RequestContext` copies request id, principal and flags into each operation.
- `export-schema` clap subcommand (`ExportSchemaArgs`, `run_export`).
- Feature `flags`: one `mbr-flags` snapshot per operation.
- Feature `contract` (wasm-compatible): canonical SDL, `assert_sdl_matches`,
  `bless_or_assert`, and `build::sdl_hash` for `build.rs`, served at `<path>/schema-hash`.

See [`llms.md`](llms.md) for wiring and [`docs/guides/graphql-and-flags.md`](../../docs/guides/graphql-and-flags.md)
for adoption and the bless workflow.
