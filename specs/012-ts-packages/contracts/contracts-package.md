# Contract: @mbround18/contracts generated artefacts and hash check

Consumers (sibling frontends, `apps/example-web`, 010's `build.rs`) depend on these names and on
the canonical form below. Changing either is a breaking change (CHANGELOG + migration note).

## Artefacts (all committed)

| Path (under `packages/contracts/`) | Producer | Consumer |
|---|---|---|
| `schema.graphql` | `apps/example-service export-schema --out packages/contracts/schema.graphql` (010 FR-007) | codegen, `contract-hash`, 010 `build.rs` `sdl_hash`, 010 contract test |
| `src/generated-ts/<Type>.ts` | `export_ts` (one per `#[derive(TS)]` type, ts-rs file naming) | `src/bridge.ts` |
| `src/generated-ts/index.ts` | `export_ts`: `export type * from "./<file>";` per type, sorted by file name | `src/bridge.ts` |
| `src/generated-ts/constants.ts` | `export_ts`: `export const <NAME> = <json> as const;` sorted by name | apps |
| `src/generated/schema.ts` | graphql-codegen `typescript` plugin | `graphql.ts`, apps |
| `src/generated/graphql.ts` | graphql-codegen `typescript-operations` + `typed-document-node`, `importSchemaTypesFrom: "./schema"`, documents = `apps/example-web/src/**/*.graphql` | apps (urql / `request`) |
| `src/contract-hash.ts` | `scripts/contract-hash.ts` → `export const CONTRACT_SDL_HASH = "<64 hex>";\n` | `api-client` (`opts.contractHash`), tests |

`make bindings` = `cargo test -p $(BINDINGS_CRATES) --features ts` → `pnpm --filter @mbround18/contracts codegen` → `pnpm --filter @mbround18/contracts contract-hash`.
`make bindings-check` = `bindings` then `git status --porcelain -- $(BINDINGS_PATHS)` must print nothing; exit 1 with the dirty list otherwise.
`make wasm-check` = for each crate in `WASM_CRATES`: `cargo check -p <crate> --target wasm32-unknown-unknown --no-default-features --locked`.

## Codegen options (fixed)

```ts
{ strictScalars: true,
  scalars: { DateTime: "string", UUID: "string", JSON: "unknown", BigInt: "number" },
  enumsAsTypes: true, useTypeImports: true, skipTypename: true, avoidOptionals: { field: true } }
```
An unmapped scalar fails codegen (`strictScalars`), which fails `bindings-check`.

## Post-generation assertions (tests in `packages/contracts/src/generated.test.ts`)

- No token `bigint` in `src/generated-ts/**` or `src/generated/**`.
- No token `any` (as a type) in `src/generated/**`.
- `CONTRACT_SDL_HASH` matches `/^[0-9a-f]{64}$/` and equals `sha256(canonical(schema.graphql))` recomputed in the test.

## Canonical SDL (shared with 010 `sdl_hash`; byte for byte)

Input: SDL text. Output: UTF-8 text hashed with SHA-256, hex lowercase.

1. Normalise line endings to `\n`; parse as SDL (`graphql` 16 `parse` with `noLocation`, Rust `async_graphql_parser::parse_schema`). Parse failure → error, no hash.
2. Drop every description and every directive (on definitions, fields, arguments, enum values, input fields, schema). Drop all type *extensions* after merging them into their base definition.
3. Order definitions: `schema` first if present, then all others sorted by name (byte order). Within a definition sort `implements` interfaces, fields, input fields, enum values and union members by name; sort each field's arguments by name.
4. Print one definition at a time, separated by exactly one blank line, trailing `\n` at end of file, two-space indent, no trailing spaces:
   - `schema {\n  query: Q\n  mutation: M\n  subscription: S\n}` (only operations present, in the order query, mutation, subscription).
   - `scalar Name`
   - `type Name implements A & B {\n  field(arg: T = default, other: U): R\n}`; `interface` same; `input Name {\n  field: T = default\n}`; `enum Name {\n  A\n  B\n}`; `union Name = A | B` (sorted).
   - Argument lists: `(` + comma-space separated `name: Type` (`= default` printed with the parser's value printer: strings double-quoted with JSON escaping, lists `[a, b]`, objects `{a: 1, b: 2}` with sorted keys) + `)`; a field with no arguments prints no parentheses.
   - Type references print as written: `Name`, `Name!`, `[Name!]!`.
   - Empty field set prints `type Name` with no braces.

Golden fixtures `crates/mbr-contract-kit/tests/fixtures/contract-hash/{basic,reordered,described,extended}.graphql` with a matching `.sha256` are asserted by `cargo test -p mbr-contract-kit --features graphql` and by `packages/contracts/src/canonical.test.ts`. `reordered` and `described` MUST hash equal to `basic`.

## Runtime check

`apps/example-service` sets `X-Contract-Hash: <CONTRACT_SDL_HASH>` on every `/graphql` response
(`SetResponseHeaderLayer`, value from `env!("CONTRACT_SDL_HASH")` produced by 010 `build.rs`).
`api-client` compares when `opts.contractHash` is given and reports via `onContractMismatch`;
it never redirects or blocks on mismatch.
