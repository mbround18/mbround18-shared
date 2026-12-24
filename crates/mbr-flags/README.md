# mbr-flags

Typed runtime feature flags without a redeploy: a `#[serde(default)]` struct, sources from
memory, a TOML/JSON file and `FLAG_*` env vars, atomic reloads and one snapshot per request.

```toml
[dependencies]
mbr-flags = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["axum", "watch"] }
```

## What is in the box

- `FlagStore<F>`: typed snapshot, `reload()` that is all-or-nothing, `subscribe()` for changes.
- Sources: `MemSource`, `FileSource` (TOML or JSON), `EnvSource` (`FLAG_<NAME>`).
- Per-scope overrides (`ScopeOverrides<F, S>`) for tenant or user specific values.
- `axum` feature: `FlagsLayer` and the `FlagsSnapshot<F>` extractor.
- `watch` feature: the flags file reloads itself on change.
- The core builds for `wasm32-unknown-unknown`.

See [`llms.md`](llms.md) and [`docs/guides/graphql-and-flags.md`](../../docs/guides/graphql-and-flags.md).
