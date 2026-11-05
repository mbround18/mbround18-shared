# Implementation Plan: TypeScript Packages and Contract Kit

**Branch**: `012-ts-packages` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/012-ts-packages/spec.md`

## Summary

Lift the browser plumbing that six sibling frontends copy by hand into one Rust crate and six
`@mbround18/*` pnpm packages, and prove them with a thin reference frontend. `crates/mbr-contract-kit`
fixes the dual-target schema-crate convention (`graphql` / `ts` / `wasm` features, serde-only
wasm32-clean default), ships `export_ts` (ts-rs with `with_large_int("number")`, clean out-dir,
barrel, `constants.ts`, required-name and `bigint` assertions) and `mk/bindings.mk` (`bindings`,
`bindings-check`, `wasm-check`). `packages/contracts` holds the committed SDL, the two-output
graphql-codegen result and `CONTRACT_SDL_HASH`, hashed with the same canonical form as 010's
`sdl_hash`. `packages/api-client` is the POST-only same-origin fetch/urql client that turns 006's
401/403/503 problem bodies into `AccessEvents`; `packages/auth-client` is the BFF-only gate
(`signInHref`, unauthenticated store, `<AuthGate>`, `useMe`, `signedInBefore`) plus a thin
`@simplewebauthn/browser` wrapper over 006's passkey routes; `packages/wasm-loader`,
`packages/vite-config` and `packages/playwright-config` are presets. `apps/example-web` consumes
every package via `workspace:*` and runs Playwright per feature area against the real
`apps/example-service` BFF served from `--static-dir`.

## Technical Context

**Language/Version**: Rust 1.99.1 (edition 2024, workspace pin) for `mbr-contract-kit`; TypeScript 5.9+ (strict, `verbatimModuleSyntax`, `noUncheckedIndexedAccess`, no `any`) on Node 24 LTS with pnpm 10 (`packageManager` field) for `packages/*` and `apps/example-web`.

**Primary Dependencies**:
- Rust: `ts-rs` 11 (feature `ts`), `tsify-next` + `wasm-bindgen` 0.2 (feature `wasm`), `serde`, `serde_json`, `thiserror`; `graphql` feature re-exports `assert_sdl_matches` / `bless_or_assert` from 010's `mbr-graphql-axum` `contract` feature (no axum). `uuid/js` and `getrandom/wasm_js` enabled under `wasm` for `wasm32`.
- TS runtime: React 19, `urql` 5 + `@urql/core` + `@urql/exchange-graphcache`, `graphql` 16, `@simplewebauthn/browser` 13 (auth-client passkeys subpath only).
- TS tooling: Vite 8 (Rolldown), `@vitejs/plugin-react`, `vite-plugin-wasm`, `@graphql-codegen/cli` 6 with `typescript`, `typescript-operations`, `typed-document-node` plugins, Vitest 4, `@testing-library/react`, `jsdom`, Playwright 1.5x (`@playwright/test`), `dotenv`, `wasm-pack` (documented for adopters; not run in this repo's CI).

**Storage**: N/A (browser `localStorage` for one hint key, guarded).

**Testing**: Vitest per package with mocked `fetch` / `localStorage` / `location`, no network, no real timers; `cargo test -p mbr-contract-kit` and `cargo test -p example-contracts --features ts,graphql` for the kit; `make bindings-check` and `make wasm-check` as drift gates; Playwright projects per feature area in `apps/example-web` against the built example service.

**Target Platform**: Evergreen browsers (ES2022 modules); Node 24 for tooling; `wasm32-unknown-unknown` for schema crates; Linux x86_64 CI.

**Project Type**: Monorepo additions: one library crate, one example contracts crate, six TS library packages, one example web app.

**Performance Goals**: `pnpm -r check && pnpm -r test` for all `packages/*` < 60 s warm (SC-002); example-web smoke project < 2 min including server start; vendor chunk groups keep `react` and `urql` cacheable across deploys.

**Constraints**: Hardened defaults are non-overridable where the spec says so: `POST` only, `credentials: "same-origin"`, marker header `X-Requested-With` always present, no bearer tokens or PKCE in the browser, `assetsInlineLimit: 0`, `reuseExistingServer: false`. Generated files are committed and drift fails CI on the first run (SC-003). Packages export TS source (no build step). `packages/ui` is out of scope.

**Scale/Scope**: 1 Rust crate + 1 example crate (~600 LOC), 6 packages (~1.5k LOC + tests), 1 example app (2 routes), 4 Playwright feature areas, ~70 tasks.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-contract-kit` default features depend only on `serde`/`serde_json`/`thiserror`; ts-rs, tsify/wasm-bindgen and async-graphql are feature-gated adapters. On the TS side `api-client` exposes `request()` with zero urql imports and `createApiClient()` as the urql adapter over the same `createRequest` transport; `auth-client`'s store is framework-free with `<AuthGate>` / `urqlAuthExchange` as React/urql adapters. `createRequest` takes `fetchImpl` so tests and non-browser callers inject their transport. |
| II. Adoptable in one line | PASS | Every package: `pnpm add @mbround18/<name>@workspace:*` (or git dep), one `import`, README snippet, `llms.md` with the six 001 sections; 001's `xtask llms` already enumerates `packages/*` (R3) and this plan verifies it. Kit README shows the manifest block for a schema crate (FR-001). Exported constants (FR-020) stop adopters retyping header names and codes. |
| III. Modern Rust, strictly linted | PASS | Kit inherits workspace lints, `forbid(unsafe_code)`, `thiserror` `#[non_exhaustive] Error`, minimal default features. `wasm-check` enforces wasm32 cleanliness of default features. TS equivalent: `strict`, `verbatimModuleSyntax`, `noUncheckedIndexedAccess`, ESLint `no-explicit-any` as error. |
| IV. Test-first & deterministic | PASS | Vitest tests written before implementation per story; fake clocks only; mocked `fetch`; `export_ts` tested against a fixture crate; the canonical-SDL hash has a shared fixture asserted by both the Rust and TS test suites so the two implementations cannot drift silently. Playwright segmented per feature area (constitution IV last bullet). |
| V. Observability & operability | PASS | `api-client` attaches `X-Request-Id` (`crypto.randomUUID()`) to every request and to every thrown error so browser failures correlate with 004's server traces; example-service serves `apps/example-web/dist` via `--static-dir` and exposes `X-Contract-Hash`; `/auth/*`, `/graphql` proxied in dev. No new servers. |
| Workspace layout | PASS | `crates/mbr-contract-kit` (library), `packages/*` under `@mbround18/`, `apps/example-web` thin, `pnpm-workspace.yaml` gains `apps/*`. `example-contracts` is a sub-crate of `apps/example-service` (reference wiring, `publish = false`) — see Complexity Tracking. |
| `@mbround18/` scope | PASS | All six packages are `@mbround18/contracts`, `@mbround18/wasm-loader`, `@mbround18/api-client`, `@mbround18/auth-client`, `@mbround18/vite-config`, `@mbround18/playwright-config`; the app is `@mbround18/example-web` (`private: true`). |

Post-design re-check: no violations. One justified deviation recorded below.

## Phase 0: Research

See [research.md](research.md). Decisions: ts-rs under `ts` as the primary export path, tsify-next + wasm-bindgen only under `wasm` (R1); wasm-pack for adopters, `cargo check --target wasm32` as the CI gate (R2); canonical-SDL SHA-256 with a cross-language golden fixture (R3); two-output codegen with committed generated files, client preset rejected (R4); `loading ??=` lazy WASM init with reset (R5); fetch wrapper hardening (R6); BFF-only auth with `@simplewebauthn/browser` over 006 routes (R7); Vite preset shape (R8); Playwright preset shape (R9); publishing = workspace + git tag (R10).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): the public TS API of each package and the Rust API of the kit.

### Contracts

- [contracts/contracts-package.md](contracts/contracts-package.md): generated artefact names, codegen config, canonical SDL and hash check.
- [contracts/api-client.md](contracts/api-client.md): request shape, headers, problem-body dispatch, error classes.
- [contracts/auth-client.md](contracts/auth-client.md): every 006 endpoint the package calls and the redirect contract.
- [contracts/vite-config.md](contracts/vite-config.md): the `UserConfig` the preset emits.
- [contracts/playwright-config.md](contracts/playwright-config.md): the projects and `webServer` the preset emits.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/012-ts-packages/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── contracts-package.md
│   ├── api-client.md
│   ├── auth-client.md
│   ├── vite-config.md
│   └── playwright-config.md
└── tasks.md
```

### Source Code (repository root)

```text
Makefile                                 # += include crates/mbr-contract-kit/mk/bindings.mk; check += bindings-check wasm-check; e2e target
package.json                             # scripts += codegen, e2e
pnpm-workspace.yaml                      # packages/*, apps/*
tsconfig.base.json                       # from 001 (strict, verbatimModuleSyntax, noUncheckedIndexedAccess)
.github/workflows/ci.yml                 # web job: web-check; new e2e job
.e2e-env/default.env                     # BASE_URL, PORT for the smoke run

crates/mbr-contract-kit/
├── Cargo.toml                           # features: default=[], graphql, ts, wasm
├── README.md                            # manifest block for a schema crate
├── llms.md
├── mk/bindings.mk                       # bindings, bindings-check, wasm-check
├── src/lib.rs                           # feature docs, re-exports
├── src/error.rs                         # Error, Result
├── src/export_ts.rs                     # [ts] ExportConfig, Report, export_ts
├── src/contract.rs                      # [graphql] re-export assert_sdl_matches, bless_or_assert
├── src/wasm.rs                          # [wasm] tsify re-exports, json_compatible serializer helper
├── tests/export_ts.rs                   # fixture types; clean/barrel/constants/required/bigint/collision
└── tests/fixtures/contract-hash/        # *.graphql + *.sha256 shared with packages/contracts

apps/example-service/
├── Cargo.toml                           # += example-contracts dep; set X-Contract-Hash on /graphql
├── build.rs                             # 010 sdl_hash -> CONTRACT_SDL_HASH
├── src/main.rs                          # += SetResponseHeaderLayer("X-Contract-Hash")
└── contracts/                           # example-contracts crate (publish = false)
    ├── Cargo.toml                       # default serde-only; graphql, ts, wasm via mbr-contract-kit
    ├── src/lib.rs                       # Me, Item, etc. #[derive(Serialize, Deserialize, TS?, SimpleObject?)]
    ├── src/constants.rs                 # values exported into constants.ts
    └── tests/export_bindings.rs         # export_ts(packages/contracts/src/generated-ts, cfg)

packages/contracts/                      # @mbround18/contracts
├── package.json                         # scripts: codegen, contract-hash, check, lint, test
├── tsconfig.json
├── llms.md  README.md
├── schema.graphql                       # written by `example-service export-schema`
├── codegen.ts                           # defineCodegen({schema, documents, out})
├── scripts/contract-hash.ts             # canonical SDL -> SHA-256 -> src/contract-hash.ts
├── src/index.ts                         # export * from generated, bridge, contract-hash
├── src/bridge.ts                        # export * from "./generated-ts" (hand-written shim)
├── src/generated-ts/                    # export_ts output: <Type>.ts, index.ts, constants.ts
├── src/generated/schema.ts              # codegen `typescript`
├── src/generated/graphql.ts             # codegen operations + typed-document-node
├── src/contract-hash.ts                 # export const CONTRACT_SDL_HASH
└── src/*.test.ts                        # canonical hash fixture test, no-bigint / no-any scan

packages/wasm-loader/                    # @mbround18/wasm-loader
├── package.json  tsconfig.json  llms.md  README.md
├── src/index.ts
├── src/lazy.ts                          # createLazyWasm
├── src/vite.ts                          # viteWasmAlias (subpath export "./vite")
└── src/*.test.ts

packages/api-client/                     # @mbround18/api-client
├── package.json  tsconfig.json  llms.md  README.md
├── src/index.ts
├── src/constants.ts                     # MARKER_HEADER, MARKER_VALUE, REQUEST_ID_HEADER, CSRF_HEADER, CONTRACT_HASH_HEADER, UNAUTHENTICATED_CODE
├── src/errors.ts                        # AccessError, HttpError, GraphQLError
├── src/request.ts                       # createRequest (fetch wrapper)
├── src/document.ts                      # document<R,V>()
├── src/lite.ts                          # request(doc, vars, signal) — no urql import
├── src/urql.ts                          # createApiClient, errorExchange
└── src/*.test.ts

packages/auth-client/                    # @mbround18/auth-client
├── package.json  tsconfig.json  llms.md  README.md
├── src/index.ts
├── src/constants.ts                     # SIGNED_IN_BEFORE_KEY, UNAUTHENTICATED_CODE re-export
├── src/sign-in-href.ts
├── src/store.ts                         # createUnauthenticatedStore
├── src/urql-exchange.ts                 # urqlAuthExchange
├── src/auth-gate.tsx                    # <AuthGate>
├── src/use-me.ts                        # useMe
├── src/signed-in-before.ts
├── src/passkeys.ts                      # subpath "./passkeys": @simplewebauthn/browser over 006 routes
└── src/*.test.ts(x)

packages/vite-config/                    # @mbround18/vite-config
├── package.json  tsconfig.json  llms.md  README.md
├── src/index.ts                         # vitePreset
├── src/brotli.ts                        # closeBundle plugin, build only
├── src/csp-check.ts                     # generateBundle HTML scan
└── src/*.test.ts

packages/playwright-config/              # @mbround18/playwright-config
├── package.json  tsconfig.json  llms.md  README.md
├── src/index.ts                         # defineProjects, definePlaywrightConfig
├── src/env.ts                           # .e2e-env loader
└── src/*.test.ts

apps/example-web/                        # @mbround18/example-web (private)
├── package.json  tsconfig.json  index.html  llms.md
├── vite.config.ts                       # vitePreset + viteWasmAlias
├── playwright.config.ts                 # definePlaywrightConfig({ featureAreas: ["smoke","auth","api","wasm"], ... })
├── src/main.tsx                         # Provider + <AuthGate> + React.lazy routes
├── src/client.ts                        # createApiClient({ events }) wired to the store
├── src/pages/Home.tsx                   # useMe + typed query
├── src/pages/Wasm.tsx                   # createLazyWasm route
├── src/queries/me.graphql               # codegen documents source
├── src/wasm-stub.ts
└── tests/e2e/{smoke,auth,api,wasm}/*.spec.ts
```

**Structure Decision**: One new library crate under `crates/`, one reference contracts sub-crate
under `apps/example-service/contracts` (wasm32-checkable, mirrors the convention adopters follow),
six source-exported TS packages under `packages/` and one thin app under `apps/`. The Makefile
includes the kit's `mk/bindings.mk` so the root `check` target and CI gain `bindings-check` and
`wasm-check` without a second task runner.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| `example-contracts` crate under `apps/example-service/contracts` (library-shaped code in `apps/`) | `wasm-check` and the `ts` export test need a crate whose default features are wasm32-clean; a binary that links axum, tokio and sqlx cannot be checked for `wasm32-unknown-unknown`. The sub-crate is the worked example of the schema-crate convention the kit documents, `publish = false`, and consumed only by `example-service` and the export test. | Putting the types inside `mbr-contract-kit` tests exercises nothing end-to-end; a `crates/example-contracts` would put example code in the product directory; keeping the types in the binary makes acceptance scenario 4 untestable. |
