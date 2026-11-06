## Purpose
Runtime feature flags without a redeploy. You define a plain `#[serde(default)]` struct and `impl_flags!(MyFlags)`. `FlagStore<F>` holds one typed snapshot (`Arc<F>` behind `ArcSwap`). Sources load in order, later winning per flag: `MemSource`, `FileSource` (TOML or JSON by extension), `EnvSource` (`FLAG_<NAME>`). `reload()` swaps the snapshot only when every source loads, returns the names of changed flags and notifies subscribers only on a change. A bad reload keeps the old snapshot and logs one `warn`. Optional per-scope overrides (`ScopeOverrides<F, S>`) layer on top for a tenant or user.

## When not to use
- Do not use for secrets or connection settings; those are `mbr-config` and are read once at startup.
- Do not use for long-lived experiments that need targeting rules, percentages or an admin UI; that is a flag service.
- Do not read `store.snapshot()` more than once per request; take one snapshot (the axum extractor does) so a request never sees two versions.

## Features
- (none): `Flags`, `impl_flags!`, `FlagStore` / `FlagStoreBuilder` (`.source()`, `.scope_overrides()`, `.finish()`), `snapshot()`, `subscribe()`, `for_scope()`, `reload()`, the three sources, `NoOverrides`, `testkit::assert_source_contract`. Builds for `wasm32-unknown-unknown`.
- `axum`: `axum::FlagsLayer::new(store)` puts a `FlagsSnapshot<F>` in each request's extensions; `FlagsSnapshot<F>` (`Deref<Target = F>`) is an extractor that fails with `NoStore` (500) when the layer is missing; `axum::Flags<F>` extracts from a `FlagStore` in router state.
- `watch`: `FileSource` watches its file with `notify` and the store reloads by itself on change.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `FLAG_<NAME>` | unset | One flag, upper-cased field name (`FLAG_NEW_CHECKOUT=true`); parsed as the field's kind. `EnvSource::prefix()` changes `FLAG_` |
| `FLAGS_FILE` | unset | Example-service convention only (not read by the crate): path of a TOML/JSON flags file for `FileSource` |

## Wiring example
```rust
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MyFlags { pub new_checkout: bool, pub greeting: String }
mbr_flags::impl_flags!(MyFlags);

let mut builder = FlagStore::<MyFlags>::builder();
if let Some(path) = std::env::var_os("FLAGS_FILE") { builder = builder.source(FileSource::new(path)); }
let flags = builder.source(EnvSource::for_flags::<MyFlags>()).finish().await?;

async fn handler(flags: FlagsSnapshot<MyFlags>) -> Json<Value> { Json(json!({ "new_checkout": flags.new_checkout })) }
let app = Router::new().route("/api/flags", get(handler)).layer(FlagsLayer::new(flags));
```

## Test adapter
`MemSource::new()` with `set(key, value)`, `clear(key)` and `replace(partial)`, then `store.reload().await` to apply; no files or env needed. `EnvSource::for_flags_with::<F>(HashMap)` takes the `mbr-config` `Lookup` seam. A custom `FlagsSource` should pass `testkit::assert_source_contract(source, key, value, mutate)`.
