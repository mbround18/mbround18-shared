# Contract: runtime flags

## Flag names

A flag is a top-level field of the adopter's `Flags` struct (`#[serde(default)]`, `snake_case` field names). The flag name is the field name. Nested structs are one flag whose value is a table; they are settable from files and `MemSource`, not from env.

## Environment source (`EnvSource`)

| Rule | Example |
|---|---|
| Variable = `<PREFIX><SCREAMING_SNAKE(flag)>`; default prefix `FLAG_` | `new_checkout` → `FLAG_NEW_CHECKOUT` |
| Lookup through 002 `Lookup` (so `FLAG_X_FILE` also works via `Resolver`) | tests inject `HashMap<String, String>` |
| Unset variable → flag not in the partial (default or lower source wins) | |
| Value parsing by the field's kind in `F::default()`: bool ← `true`/`false`/`1`/`0` (case-insensitive); integer ← `i64` literal; float ← `f64` literal; string ← verbatim (no trimming beyond 002's) | `FLAG_RETRIES=3`, `FLAG_GREETING=hi` |
| Mismatch (e.g. `FLAG_NEW_CHECKOUT=maybe`) | `FlagsError::Parse { source_name: "env", key, reason }` → startup failure / reload kept-previous |
| Lists, tables, null | not addressable from env; use a file |

## File source (`FileSource`)

- `path.toml` → TOML table; `path.json` → JSON object; other extension → `FlagsError::UnsupportedFormat`.
- Top-level keys are flag names; values must match the field kinds (serde does the check at deserialise time → `FlagsError::Deserialize`).
- Unknown keys are ignored with a `debug` log naming them (so a renamed flag does not break startup); adopters wanting strictness add `#[serde(deny_unknown_fields)]`.

```toml
# flags.toml
new_checkout = true
greeting = "hello"
[limits]
max_items = 50
```

## Memory source (`MemSource`)

In-memory `Partial`; `set`/`clear`/`replace` then `store.reload().await`. The reference adapter for `testkit::assert_source_contract` and the dev seed.

## Precedence and merge

- `FlagStore::<F>::builder().source(a).source(b).source(c).finish().await?` — later sources win per top-level key. Recommended: `MemSource` → `FileSource` → `EnvSource`.
- Merge is per top-level key over `F::default()` as JSON; a nested table replaces the whole nested value (no deep merge).
- `finish()` performs the first load; any source error fails startup (`FlagsError` → 002 `StartError::Config`, exit 2).

## Reload semantics

| Trigger | Behaviour |
|---|---|
| `store.reload().await` | re-run all sources in order; on success swap snapshot, notify `subscribe()` receivers, emit `flags.reloaded` with changed field names; on any source error keep previous snapshot, emit `flags.reload_failed` (`warn`), return `Err` |
| File change (`watch` feature) | `notify` event on the file's parent directory filtered to the file path → `reload()`; no polling, no debounce |
| File becomes invalid | previous snapshot retained; one `flags.reload_failed` warning per failure streak |
| File deleted | previous snapshot retained; one warning; re-applied on the next successful write (parent-dir watch re-arms) |
| Env changed | picked up on the next `reload()`; nothing watches the environment (restart in practice) |

## Reading flags

| Where | How | Consistency |
|---|---|---|
| anywhere | `store.snapshot()` → `Arc<F>` | point-in-time; one `ArcSwap` load, no lock/alloc |
| axum handler | `Flags<F>` extractor (`Arc<FlagStore<F>>: FromRef<S>`) | reuses `FlagsSnapshot<F>` from request extensions if `FlagsLayer<F>` ran, else snapshots once at extraction |
| tower layers / GraphQL | `FlagsLayer<F>` inserts `FlagsSnapshot<F>` into request extensions; `mbr-graphql-axum` (feature `flags`) copies it into operation data (`ctx.data::<FlagsSnapshot<F>>()`) | one snapshot per request shared by layers, handler and all operations in a batch |
| per tenant | `store.for_scope(&scope)?` with a `ScopeOverrides<F, S>` | merged over the current snapshot at call time; global snapshot untouched; allocates |
| change-driven | `store.subscribe()` → `watch::Receiver<Arc<F>>` | every applied reload, in order |

## Tracing

- `flags.reloaded` (`info`): `changed = ["new_checkout"]`, `sources = 3`. Field names only — never values.
- `flags.reload_failed` (`warn`): `source = "file"`, `error.kind = "parse"`, `error = %e`.

## Features

`axum` (extractor, layer, `FlagsSnapshot`), `watch` (`FileSource::changes`, store watch task). Core compiles with no features on `wasm32-unknown-unknown`.
