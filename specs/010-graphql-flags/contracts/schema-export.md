# Contract: schema export, canonical SDL and hash

Shared with 012 (`packages/contracts`, `contract-hash`). Changing anything in "Canonical form" or "Hash" is a breaking change for both sides and needs a CHANGELOG + `docs/guides/` migration note.

## File

- Location: `packages/contracts/schema.graphql` (012 FR-004). Adopting repos choose their own path; the example service uses this one.
- Content: `Schema::sdl()` output as produced by async-graphql 7, LF line endings, exactly one trailing `\n`, UTF-8, no BOM. Written atomically (temp file + rename in the same directory).
- Writers: `apps/example-service export-schema --out packages/contracts/schema.graphql` and the bless path of `bless_or_assert`.

## `export-schema` subcommand

```text
<bin> export-schema [--out <PATH>]
```
- Writes the SDL to `--out` (creating parent directories) or stdout.
- Runs before any listener, database or telemetry initialisation; exits 0 on success, 1 on I/O error (message on stderr). Never starts the server.
- Library surface: `mbr_graphql_axum::export::{ExportSchemaArgs, run_export}`.

## Contract test helper

```rust
mbr_graphql_axum::contract::bless_or_assert(path, &actual_sdl, "EXAMPLE_SCHEMA_BLESS")?;
```
| Condition | Behaviour |
|---|---|
| `<VAR>` unset / not `1`/`true` | read `path`, `assert_sdl_matches(expected, actual)`; `Err(Mismatch{diff})` on drift; `Err(Read{hint})` if the file is missing ("run with `<VAR>=1`") |
| `<VAR>=1` or `true`, `CI` unset or empty | write `actual` to `path` (atomic), `Ok(())` |
| `<VAR>=1` or `true`, `CI` non-empty | `Err(BlessInCi{var})` — nothing written |

Variable naming: `<PREFIX>_SCHEMA_BLESS`; the example service uses `EXAMPLE_SCHEMA_BLESS`; 012 passes `CONTRACT_BLESS` through the same helper.

## Canonical form (normalisation)

Input: an SDL document. Output: UTF-8 text.

1. Parse with `async_graphql_parser::parse_schema` (Rust) / `graphql-js` `parse` (TS). Syntax error → `ContractError::Parse`.
2. Fold every `extend type|interface|input|enum|union|scalar|schema` into its base definition.
3. Discard: all descriptions; all directive applications (`@deprecated`, `@oneOf`, custom); all directive definitions (`directive @x ...`).
4. Emit fact lines (each exactly as shown, single spaces, no trailing whitespace):
   - `schema.query = <Type>`; `schema.mutation = <Type>`; `schema.subscription = <Type>` (only those declared). With no `schema {}` / `extend schema` block the GraphQL default root names apply: each of `Query`, `Mutation`, `Subscription` that is defined emits its line
   - `scalar <Name>`
   - `type <Name>`; one `type <Name> implements <Iface>` per implemented interface
   - `interface <Name>`; one `interface <Name> implements <Iface>` per implemented interface
   - `union <Name> = <Member>` one per member (a union with no members emits nothing)
   - `enum <Name>`; `enum <Name>.<VALUE>` one per value
   - `input <Name>`
   - fields of `type`/`interface`: `<Name>.<field>(<args>): <Type>` when the field has arguments, else `<Name>.<field>: <Type>`; `<args>` = arguments sorted by name, joined by `, `, each `<arg>: <Type>` or `<arg>: <Type> = <default>`
   - fields of `input`: `<Name>.<field>: <Type>` or `<Name>.<field>: <Type> = <default>`
   - `<Type>` is the type reference as written: `String`, `String!`, `[Int!]!`
   - `<default>` is the GraphQL const-value literal: `true`, `3`, `1.5`, `"s"` (double-quoted, GraphQL string escaping), `ENUM_VALUE`, `null`, `[1, 2]` (`, ` separated), `{a: 1, b: "x"}` with keys sorted bytewise and `, ` separated. Strings use graphql-js `print` escaping: `\"`, `\\`, `\b`, `\f`, `\n`, `\r`, `\t`, and `\uXXXX` (upper-case hex) for other C0 controls and U+007F–U+009F. Numbers print as parsed (`1.5`, `10`)
5. Remove duplicate lines, then sort all lines bytewise (byte-wise `Ord` on UTF-8 / JS default sort on code units — identical for the ASCII that GraphQL names allow).
6. Join with `\n` and append one final `\n`.

Properties: order-insensitive, description- and directive-insensitive; sensitive to names, type references, nullability, arguments and defaults.

## Hash

`CONTRACT_SDL_HASH` = lowercase hex SHA-256 of the canonical-form bytes (not of the file).

- Rust: `mbr_graphql_axum::build::sdl_hash(path) -> Result<String, ContractError>` from `build.rs`, which also prints `cargo:rustc-env=CONTRACT_SDL_HASH=<hex>` and `cargo:rerun-if-changed=<path>`; consumers read `env!("CONTRACT_SDL_HASH")`.
- TS (012): `contract-hash` script computes the same bytes from `schema.graphql` and writes `export const CONTRACT_SDL_HASH = "<hex>"`.
- Cross-language pin: `crates/mbr-graphql-axum/tests/fixtures/base.graphql` and its expected hash are recorded in `tests/build_hash.rs`; 012 copies the fixture into `packages/contracts/test/` and asserts the identical literal. Frozen literal: `154a683f66177cb5b25ec85dd1d9142bf7d5aac6b61677b3d23eab61f5aacf9b` (canonical text in `tests/fixtures/base.canonical.txt`).
- Served: `GET <path>/schema-hash` (`text/plain`) and `X-Contract-Hash` on `<path>` responses when `.schema_hash(env!("CONTRACT_SDL_HASH"))` is used.

## Makefile targets (added by this feature)

| Target | Runs | Exit |
|---|---|---|
| `schema-check` | `cargo test -p example-service --test schema_contract --locked` | 1 on drift / missing file |
| `schema-bless` | `EXAMPLE_SCHEMA_BLESS=1 cargo test -p example-service --test schema_contract --locked` | 1 if `CI` is set |
| `wasm-check` | `cargo build --locked --target wasm32-unknown-unknown -p mbr-graphql-axum --no-default-features --features contract` and `-p mbr-flags --no-default-features` | cargo's |

`test` already covers `schema-check` (it is a normal integration test); `schema-check` exists for a fast local loop and CI log clarity. `check` gains `wasm-check`.
