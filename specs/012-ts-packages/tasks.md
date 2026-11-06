# Tasks: TypeScript Packages and Contract Kit

**Input**: Design documents from `/specs/012-ts-packages/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/

**Tests**: Requested by the spec (FR-015: Vitest per package covering the acceptance scenarios; FR-016: Playwright in `apps/example-web`). Tests are written first and must fail before the implementation task that follows them.

**Organization**: Tasks are grouped by user story in priority order (US1, US2 = P1; US3, US4 = P2; US5, US6 = P3). Each story is independently testable with `pnpm --filter <pkg> test` plus its Playwright project in `apps/example-web`.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (US1–US6)
- Exact file paths are given relative to the repository root

## Path Conventions

Rust library: `crates/mbr-contract-kit/`; reference schema crate: `apps/example-service/contracts/`; TS packages: `packages/<name>/src/` with colocated `*.test.ts`; example app: `apps/example-web/` with Playwright specs in `apps/example-web/tests/e2e/<feature>/`.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Workspace wiring every package relies on

- [x] T001 Update `pnpm-workspace.yaml` to `packages: ["packages/*", "apps/*"]`; add root `package.json` scripts `codegen` (`pnpm --filter @mbround18/contracts codegen && pnpm --filter @mbround18/contracts contract-hash`) and `e2e` (`pnpm --filter @mbround18/example-web build && pnpm --filter @mbround18/example-web exec playwright test`); add `devDependencies` shared by all packages: `typescript@^5.9`, `vitest@^4`, `eslint@^9`, `typescript-eslint`, `@types/node@^24`
- [x] T002 [P] Create root `eslint.config.js` (flat config, `typescript-eslint` strict-type-checked, `@typescript-eslint/no-explicit-any: error`, `@typescript-eslint/consistent-type-imports: error`, ignore `**/generated*/**`, `**/dist/**`, `**/pkg/**`) and verify `tsconfig.base.json` from 001 has `strict`, `verbatimModuleSyntax`, `noUncheckedIndexedAccess`, `isolatedModules`, `module: ESNext`, `moduleResolution: Bundler`, `jsx: react-jsx`, `types: []`
- [x] T003 [P] Create the package skeletons with identical shape (`package.json` `{ name: "@mbround18/<name>", type: "module", version from root, exports: { ".": { types: "./src/index.ts", default: "./src/index.ts" } }, scripts: { check: "tsc --noEmit", lint: "eslint src", test: "vitest run" } }`, `tsconfig.json` extending `../../tsconfig.base.json` with `include: ["src"]`, empty `src/index.ts`, `vitest.config.ts`) for `packages/contracts`, `packages/wasm-loader`, `packages/api-client`, `packages/auth-client`, `packages/vite-config`, `packages/playwright-config`
- [x] T004 [P] Add `.gitignore` entries: `apps/example-web/dist`, `apps/example-web/test-results`, `apps/example-web/playwright-report`, `packages/*/coverage`, `**/pkg/` (wasm-pack output)
- [x] T005 Run `pnpm install` and commit `pnpm-lock.yaml`; `pnpm -r check && pnpm -r lint && pnpm -r test` passes on the empty skeletons (Vitest `passWithNoTests: true` in each `vitest.config.ts`)

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: The kit crate, the Makefile include, the contracts crate and CI job wiring that every story builds on

**⚠️ CRITICAL**: No user story work can begin until this phase is complete

- [x] T006 Create `crates/mbr-contract-kit/Cargo.toml` (workspace-inherited package fields and lints, `[features] default = []`, `graphql = ["dep:mbr-graphql-axum", "mbr-graphql-axum/contract", "dep:async-graphql-parser", "dep:sha2"]`, `ts = ["dep:ts-rs"]`, `wasm = ["dep:tsify-next", "dep:wasm-bindgen", "dep:serde-wasm-bindgen"]`, `[target.'cfg(target_arch = "wasm32")'.dependencies] uuid = { features = ["js"] }, getrandom = { features = ["wasm_js"] }` gated under `wasm`) and `src/lib.rs` with `#![forbid(unsafe_code)]`, crate docs describing the feature convention and the manifest block, `mod error; pub use error::{Error, Result};`
- [x] T007 [P] Create `crates/mbr-contract-kit/src/error.rs` (`#[non_exhaustive] thiserror::Error` enum `Io`, `MissingRequired(Vec<String>)`, `BigIntEmitted { file }`, `FileCollision { file, types }`, `Ts(String)`, `Sdl(String)`; `pub type Result<T>`)
- [x] T008 [P] Create `crates/mbr-contract-kit/mk/bindings.mk` implementing `contracts/contracts-package.md` (`BINDINGS_CRATES`, `WASM_CRATES`, `CONTRACTS_PKG`, `BINDINGS_PATHS` variables; targets `bindings`, `bindings-check`, `wasm-check` with `## ` help annotations); add `include crates/mbr-contract-kit/mk/bindings.mk` to the root `Makefile`, extend `check: ... bindings-check wasm-check`, add `e2e` target (`pnpm e2e`), and update `specs/001-workspace-foundation/contracts/makefile-targets.md` table with the three new targets
- [x] T009 Create `apps/example-service/contracts/Cargo.toml` (`name = "example-contracts"`, `publish = false`, `crate-type = ["rlib"]`, `[features] default = []`, `graphql = ["mbr-contract-kit/graphql", "dep:async-graphql"]`, `ts = ["mbr-contract-kit/ts", "dep:ts-rs"]`, `wasm = ["mbr-contract-kit/wasm"]`) and `src/lib.rs` moving the 010 example schema's data types (`Me { id: Uuid, display_name: String, signed_in_at: DateTime }`, `Item`, `Flag`) here with `#[derive(Serialize, Deserialize)]`, `#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]`, `#[cfg_attr(feature = "graphql", derive(async_graphql::SimpleObject))]`; `src/constants.rs` with `pub const MAX_PAGE_SIZE: u32 = 100;` and `pub const SESSION_COOKIE_NAME`; add the crate to the workspace `members` and as a dependency of `example-service` (`graphql` feature); `cargo check -p example-contracts --target wasm32-unknown-unknown --no-default-features` passes
- [x] T010 [P] Create `packages/contracts/schema.graphql` by running `cargo run -q -p example-service -- export-schema --out packages/contracts/schema.graphql` (010 FR-007); create `apps/example-service/build.rs` using 010 `sdl_hash("../../packages/contracts/schema.graphql")` if 010 did not already, and `apps/example-service/src/main.rs` adds `SetResponseHeaderLayer::overriding(HeaderName::from_static("x-contract-hash"), HeaderValue::from_static(env!("CONTRACT_SDL_HASH")))` on the `/graphql` router
- [x] T011 Extend `.github/workflows/ci.yml` and `templates/ci.yml` (keep them diff-identical per 001 `templates-check`): `web` job runs `make web-install web-check`; new `bindings` job runs `make bindings-check wasm-check` (needs toolchain, rust-cache, pnpm, node, wasm32 target); new `e2e` job (needs `web`, `test`) installs Playwright chromium (`pnpm exec playwright install --with-deps chromium`), runs `make e2e`, uploads `apps/example-web/playwright-report` on failure; update `specs/001-workspace-foundation/contracts/ci-jobs.md`
- [x] T012 [P] Verify `apps/xtask` (001) enumerates `packages/*/package.json` and `apps/example-web/llms.md`; if it keys on `Cargo.toml` only, extend `apps/xtask/src/llms.rs` to read `name` from `package.json` and add a fixture package to `apps/xtask/tests/fixture_workspace/packages/demo/`; failing test first in `apps/xtask/tests/llms.rs`

**Checkpoint**: `cargo check --workspace`, `make wasm-check`, `pnpm -r check` all green; `schema.graphql` committed; CI jobs defined.

---

## Phase 3: User Story 1 - Backend author publishes typed contracts to the frontend (Priority: P1) 🎯 MVP

**Goal**: `export_ts`, canonical SDL hash, two-output codegen, `make bindings` / `bindings-check` / `wasm-check` all working end to end for `example-contracts` → `@mbround18/contracts`.

**Independent Test**: Delete `packages/contracts/src/generated-ts/`, `src/generated/`, `src/contract-hash.ts`; `make bindings` regenerates them byte-identically (`git status --porcelain` empty); edit one by hand → `make bindings-check` exits 1 naming it.

### Tests for User Story 1

> Write these first; confirm they fail before T019–T025

- [x] T013 [P] [US1] Write `crates/mbr-contract-kit/tests/export_ts.rs` with fixture types (`#[derive(Serialize, TS)] struct Big { n: u64 }`, `Nested`, two types that both `#[ts(rename = "Dup")]`): cases — out dir pre-seeded with `stale.ts` is cleaned; `index.ts` lists `export type * from "./Big";` sorted; `constants.ts` renders `export const X = 1 as const;`; `required: ["Missing"]` → `Error::MissingRequired(["Missing"])`; `bigint` never appears in any file; the `Dup` pair → `Error::FileCollision`; `Report.files` sorted and complete (`--features ts`)
- [x] T014 [P] [US1] Create golden fixtures `crates/mbr-contract-kit/tests/fixtures/contract-hash/{basic,reordered,described,extended}.graphql` (reordered = basic with fields/types shuffled; described = basic plus descriptions and `@deprecated`; extended = basic split with `extend type`) and write `crates/mbr-contract-kit/tests/canonical.rs` asserting `canonical_sdl` output equals `*.canonical.graphql` and `sdl_hash_str` equals `*.sha256`, with `reordered`/`described`/`extended` hashes equal to `basic` (`--features graphql`); compute the `.sha256` values once by hand from the canonical text with `sha256sum` and commit them
- [x] T015 [P] [US1] Write `packages/contracts/src/canonical.test.ts` loading the same fixtures via `../../../crates/mbr-contract-kit/tests/fixtures/contract-hash/` and asserting `canonicalSdl()` and `sdlHash()` match the `.canonical.graphql` / `.sha256` files
- [x] T016 [P] [US1] Write `packages/contracts/src/generated.test.ts`: scans `src/generated-ts/**` and `src/generated/**` for the tokens `bigint` and `: any` / `<any>` (zero hits), asserts `CONTRACT_SDL_HASH` matches `/^[0-9a-f]{64}$/` and equals `sdlHash(readFileSync("schema.graphql"))`, asserts `generated-ts/index.ts` exports `Me`, `Item`, and `constants.ts` exports `MAX_PAGE_SIZE`
- [x] T017 [P] [US1] Write `apps/example-service/contracts/tests/export_bindings.rs`: `export_ts::<example_contracts::Bindings>(Path::new("../../../packages/contracts/src/generated-ts"), ExportConfig { required: &["Me", "Item", "Flag"], constants: vec![("MAX_PAGE_SIZE", json!(MAX_PAGE_SIZE)), ("SESSION_COOKIE_NAME", json!(SESSION_COOKIE_NAME))] })` succeeds and the report lists at least 5 files (`--features ts`)
- [x] T018 [P] [US1] Write `crates/mbr-contract-kit/tests/bindings_mk.rs` (or a shell test `crates/mbr-contract-kit/mk/bindings_test.sh` invoked from `make test-mk`): in a temp git checkout, `make bindings-check` passes clean, exits 1 after `echo // >> packages/contracts/src/contract-hash.ts`, and `make wasm-check WASM_CRATES=example-contracts` passes

### Implementation for User Story 1

- [x] T019 [US1] Implement `crates/mbr-contract-kit/src/export_ts.rs` (`ExportConfig`, `Report`, `export_ts`): remove `*.ts` in `out_dir`, `ts_rs::Config::new().with_large_int("number").with_out_dir(out_dir)` + `export_all_into`, detect collisions by tracking `(file, type path)` before writing, write `index.ts` and `constants.ts`, scan outputs for `bigint`, check `required`; T013 and T017 pass
- [x] T020 [P] [US1] Implement `crates/mbr-contract-kit/src/contract.rs`: re-export 010's `assert_sdl_matches`, `bless_or_assert`; implement `canonical_sdl` on `async_graphql_parser` AST and `sdl_hash_str` exactly per `contracts/contracts-package.md` §Canonical SDL; T014 passes; coordinate with 010 so `mbr-graphql-axum::build::sdl_hash` calls `canonical_sdl` (one implementation on the Rust side)
- [x] T021 [P] [US1] Implement `crates/mbr-contract-kit/src/wasm.rs` (`Tsify`/`wasm_bindgen` re-exports, `json_serializer()`), and the `example-contracts` `wasm` feature path (`cfg(target_arch = "wasm32")` `uuid/js`); `cargo check -p example-contracts --features wasm --target wasm32-unknown-unknown` passes
- [x] T022 [US1] Implement `packages/contracts/src/canonical.ts` (`canonicalSdl(sdl): string`, `sdlHash(sdl): string` with `graphql` `parse` + hand printer + `node:crypto` SHA-256) and `packages/contracts/scripts/contract-hash.ts` writing `src/contract-hash.ts` (`export const CONTRACT_SDL_HASH = "<hex>";\n`, LF, deterministic); package script `contract-hash: node --experimental-strip-types scripts/contract-hash.ts` (Node 24 strips types natively); T015 passes
- [x] T023 [US1] Implement `packages/contracts/codegen.ts` (`defineCodegen({ schema, documents, out })` with the FR-005 options, two `generates` entries) and default export for this repo (`schema: "./schema.graphql"`, `documents: ["../../apps/example-web/src/**/*.graphql"]`, `out: "./src/generated"`); add `@graphql-codegen/cli@^6`, `@graphql-codegen/typescript`, `@graphql-codegen/typescript-operations`, `@graphql-codegen/typed-document-node`, `graphql@^16` to the package; script `codegen: graphql-codegen --config codegen.ts`; create `apps/example-web/src/queries/me.graphql` (`query Me { me { id displayName signedInAt } }`) so codegen has one document
- [x] T024 [US1] Create `packages/contracts/src/bridge.ts` (`export type * from "./generated-ts"; export * from "./generated-ts/constants";`) and `src/index.ts` (re-exports per data-model.md); run `make bindings`; commit `src/generated-ts/`, `src/generated/`, `src/contract-hash.ts`; T016 passes; `pnpm --filter @mbround18/contracts check lint test` green
- [x] T025 [US1] Run `make bindings-check` and `make wasm-check` clean; T018 passes; write `crates/mbr-contract-kit/README.md` with the schema-crate manifest block (FR-001: `crate-type = ["cdylib", "rlib"]` only under `wasm`), feature table, `export_bindings.rs` snippet and the `bindings.mk` include line

**Checkpoint**: Contract bundle regenerates deterministically; stale artefacts fail `make check`.

---

## Phase 4: User Story 2 - Frontend author calls the API with one import (Priority: P1)

**Goal**: `@mbround18/api-client` with `createRequest`, `createApiClient`, `document`, `request`, errors and constants.

**Independent Test**: `pnpm --filter @mbround18/api-client test` with mocked `fetch`: POST + same-origin + marker header on every call; 401 body `{"error":"unauthenticated","loginUrl":"/auth/login"}` → `onUnauthenticated("/auth/login")` once and `AccessError{code:"unauthenticated"}`.

### Tests for User Story 2

- [x] T026 [P] [US2] Write `packages/api-client/src/request.test.ts` (mock `fetch` via `vi.fn()`; stub `crypto.randomUUID` to a fixed value): forces `POST`, `credentials: "same-origin"`, `Content-Type`, `X-Requested-With: @mbround18/api-client`, `X-Request-Id`; `markerHeader` override; `csrfToken` adds `x-csrf-token` only when defined; an `init` with `method: "GET"` and `credentials: "include"` is overwritten; 401/403/503 dispatch exactly once each and throw `AccessError` with `status`, `body`, `requestId`; non-JSON 403 body → `{ error: "403" }`; 500 → `HttpError{bodyText}`; 2xx with mismatched `X-Contract-Hash` → `onContractMismatch(serverHash)` and the response is returned; matching hash → no event
- [x] T027 [P] [US2] Write `packages/api-client/src/lite.test.ts`: `request(doc, vars, signal)` posts `{query, variables}`, forwards `signal`, returns typed `data`, throws `GraphQLError{errors, extensions}` on 200 with `errors`; a static test asserts `src/lite.ts` has no `urql` import (read file, regex)
- [x] T028 [P] [US2] Write `packages/api-client/src/document.test.ts` (`document<R,V>("query Q($a: Int!) { q(a: $a) }")` yields a `TypedDocumentNode` whose `R`/`V` infer in `request` without a cast — `expectTypeOf`; invalid source throws at call time) and `packages/api-client/src/urql.test.ts` (`createApiClient` exchanges order `[cache, error, fetch]`, `preferGetMethod: false`, `url` default `/graphql`; `errorExchange` calls `onUnauthenticated` once for `extensions.code: "UNAUTHENTICATED"` and not again when `networkError` is already an `AccessError`)

### Implementation for User Story 2

- [x] T029 [P] [US2] Implement `packages/api-client/src/constants.ts` and `src/errors.ts` per data-model.md
- [x] T030 [US2] Implement `packages/api-client/src/request.ts` (`createRequest`) per `contracts/api-client.md`; T026 passes
- [x] T031 [P] [US2] Implement `packages/api-client/src/document.ts` and `src/lite.ts` (`request`); T027 and the document half of T028 pass
- [x] T032 [US2] Implement `packages/api-client/src/urql.ts` (`createApiClient`, `errorExchange` using `@urql/core` `mapExchange`, `@urql/exchange-graphcache` `cacheExchange({})`), `src/index.ts`; add `peerDependencies` `urql@^5`, `@urql/core`, `@urql/exchange-graphcache`, `graphql@^16` (+ as devDependencies); T028 passes; `check lint test` green
- [x] T033 [US2] Write `packages/api-client/README.md` (three-line adoption: `const client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } })`, `request()` for scripts, Vitest `server.deps.inline` note from research R10)

**Checkpoint**: US1 and US2 together give a typed, hardened `/graphql` call; MVP complete.

---

## Phase 5: User Story 3 - App gates pages behind BFF sign-in without redirect loops (Priority: P2)

**Goal**: `@mbround18/auth-client` session helpers, `<AuthGate>`, `useMe`, hint, `signOut`, and the `./passkeys` subpath over 006 routes.

**Independent Test**: two `signal()` calls in one render → exactly one `location.assign`; `signInHref("/auth/login", {pathname:"/a", search:"?b=1", hash:"#c"})` → `/auth/login?return_to=%2Fa%3Fb%3D1%23c`.

### Tests for User Story 3

- [x] T034 [P] [US3] Write `packages/auth-client/src/sign-in-href.test.ts`: the spec example; `loginUrl` with existing query appends with `&`; existing `return_to` → unchanged; off-origin `location` throws `RangeError`; encoding happens once
- [x] T035 [P] [US3] Write `packages/auth-client/src/store.test.ts` (`signal` increments `count`, subscribers receive `loginUrl`, unsubscribe works, synchronous dispatch) and `src/urql-exchange.test.ts` (fake operation results: `extensions.code: "UNAUTHENTICATED"` → `signal("/auth/login")`; `networkError: AccessError{code:"unauthenticated", body.loginUrl:"/x"}` → `signal("/x")`; other errors → no signal; `accessEventsFor(store).onUnauthenticated` → `signal`)
- [x] T036 [P] [US3] Write `packages/auth-client/src/auth-gate.test.tsx` (`// @vitest-environment jsdom`, `@testing-library/react`): mounted gate + two signals → `assign` called once with `signInHref` result and `fallback` rendered; `resetAuthGateForTests()` re-arms; already on login path → no assign; children render when no signal
- [x] T037 [P] [US3] Write `packages/auth-client/src/use-me.test.tsx` (jsdom; urql `Provider` with a mocked client via `fromValue`): resolved `me` → `{ me, loading: false }` and `localStorage["mbr:signedInBefore"] === "1"`; `UNAUTHENTICATED` error → key removed; and `src/signed-in-before.test.ts` (`localStorage` throwing → `signedInBefore() === false`, setters do not throw)
- [x] T038 [P] [US3] Write `packages/auth-client/src/passkeys.test.ts` (mock `fetch` and `vi.mock("@simplewebauthn/browser")`): `registerPasskey("laptop")` calls `POST /auth/passkeys/register/start`, passes `optionsJSON` to `startRegistration`, posts the result plus `nickname` to `/auth/passkeys/register/finish`, returns `recoveryCodes` when present; `loginWithPasskey()` uses `/auth/passkeys/login/start|finish`; `listPasskeys` GET, `renamePasskey` PATCH, `deletePasskey` DELETE, `recoverWithCode` POST `/auth/recovery`; every call carries the marker header and `credentials: "same-origin"`; a 403 `credential_cloned` surfaces as `AccessError` (`src/sign-out.test.ts`: `signOut()` POSTs `/auth/logout`)

### Implementation for User Story 3

- [x] T039 [P] [US3] Implement `packages/auth-client/src/constants.ts`, `src/sign-in-href.ts`; T034 passes
- [x] T040 [P] [US3] Implement `packages/auth-client/src/store.ts`, `src/urql-exchange.ts` (`urqlAuthExchange`, `accessEventsFor`); T035 passes
- [x] T041 [US3] Implement `packages/auth-client/src/auth-gate.tsx` (module-level `redirected` flag, `useEffect` subscribe, `useSyncExternalStore` for count, `assign` prop default `window.location.assign`); T036 passes
- [x] T042 [US3] Implement `packages/auth-client/src/signed-in-before.ts` and `src/use-me.ts` (urql `useQuery` with `MeDocument` from `@mbround18/contracts` as default; maintains the hint); T037 passes
- [x] T043 [P] [US3] Implement `packages/auth-client/src/sign-out.ts` (`signOut` via `createRequest`) and `src/passkeys.ts` (subpath export `"./passkeys"` in `package.json`; `@simplewebauthn/browser@^13` as a regular dependency of the subpath, `react@^19`, `urql@^5` as peers); T038 passes
- [x] T044 [US3] Write `packages/auth-client/src/index.ts`, `README.md` (states "no PKCE, no tokens in the browser; all sign-in via the 006 BFF" with a link to `specs/006-auth/spec.md`; `<AuthGate>` + `createApiClient` wiring snippet; passkeys subpath snippet); `check lint test` green

**Checkpoint**: A 401 storm in the example app yields one redirect (verified end-to-end in Phase 9).

---

## Phase 6: User Story 4 - Frontend author builds and dev-serves with the shared Vite preset (Priority: P2)

**Goal**: `@mbround18/vite-config` `vitePreset`, brotli plugin, CSP check plugin.

**Independent Test**: `pnpm --filter @mbround18/vite-config test`; later, `apps/example-web` `dist/` has `.br` siblings for every `.js`/`.css` and the manifest names `vendor-react` and `vendor-urql`.

### Tests for User Story 4

- [x] T045 [P] [US4] Write `packages/vite-config/src/preset.test.ts`: proxy entries `/graphql` and `/auth` with `target`, `changeOrigin: true`, `ws: true`; extra `proxyPaths`; `assetsInlineLimit === 0`; `chunkSizeWarningLimit === 250`; groups `vendor-react`, `vendor-urql` present, `vendor-d3` only with `d3: true`, `extra` groups named `vendor-<name>`; `brotliPlugin` present only when `command === "build"`; `cspCheckPlugin` only with `csp.check`; `server.warmup.clientFiles`
- [x] T046 [P] [US4] Write `packages/vite-config/src/brotli.test.ts` (temp dir with `a.js` 2 KiB, `tiny.js` 10 B, `b.css`; run plugin `closeBundle` with a fake `config.build.outDir`; `.br` exists for `a.js` and `b.css`, not `tiny.js`; originals untouched; decompresses to the same bytes) and `src/csp-check.test.ts` (fake `generateBundle` bundle with inline `<script>`, `onclick=`, `data:` href, and a clean file; `this.error` called naming the offending file and reason; clean passes)

### Implementation for User Story 4

- [x] T047 [P] [US4] Implement `packages/vite-config/src/brotli.ts` and `src/csp-check.ts`; T046 passes
- [x] T048 [US4] Implement `packages/vite-config/src/index.ts` (`vitePreset`, `VENDOR_GROUPS`) per `contracts/vite-config.md`; peers `vite@^8`, `@vitejs/plugin-react@^5`; T045 passes; `check lint test` green
- [x] T049 [US4] Write `packages/vite-config/README.md`: the three-line `vite.config.ts`, `React.lazy` route convention, `--static-dir dist` serving note, how to override a field

**Checkpoint**: Preset unit-verified; build verification happens with the example app in Phase 9.

---

## Phase 7: User Story 5 - QA author gets segmentable Playwright suites from one call (Priority: P3)

**Goal**: `@mbround18/playwright-config` `defineProjects`, `definePlaywrightConfig`, `loadE2eEnv`.

**Independent Test**: `pnpm --filter @mbround18/playwright-config test`; `apps/example-web` runs `--project smoke` alone.

### Tests for User Story 5

- [x] T050 [P] [US5] Write `packages/playwright-config/src/projects.test.ts`: `defineProjects(["auth","dashboard"])` → names, `testDir`, `grepInvert`, `serial` with `grep`, `workers: 1`, `dependencies`; `[]` → `serial` only with `dependencies: []`; `gpu: "angle"` args present, otherwise absent; multiple browsers naming
- [x] T051 [P] [US5] Write `packages/playwright-config/src/env.test.ts` (temp `.e2e-env/` dir; `E2E_PROJECT=staging` with file → vars loaded before `baseURL`; without file → error naming the path; unset + `default.env` present → loaded; unset + absent → no-op) and `src/config.test.ts` (`webServer.command === "<cmd> --strictPort --port 4173"`, `reuseExistingServer === false`, `fullyParallel`, `forbidOnly` follows `CI`, `baseURL` from `BASE_URL` set by the env file, `globalSetup`/`globalTeardown` passthrough)

### Implementation for User Story 5

- [x] T052 [P] [US5] Implement `packages/playwright-config/src/env.ts` (`loadE2eEnv` with `dotenv`); env half of T051 passes
- [x] T053 [US5] Implement `packages/playwright-config/src/index.ts` (`defineProjects`, `definePlaywrightConfig`) per `contracts/playwright-config.md`; peer `@playwright/test@^1.50`, dep `dotenv@^16`; T050 and T051 pass; `check lint test` green
- [x] T054 [US5] Write `packages/playwright-config/README.md`: `playwright.config.ts` snippet, `.e2e-env/<project>.env` convention, `--project <area>` usage, `@serial` tagging

**Checkpoint**: Config shape verified; real run happens in Phase 9.

---

## Phase 8: User Story 6 - App builds before the WASM package exists (Priority: P3)

**Goal**: `@mbround18/wasm-loader` `createLazyWasm` and `viteWasmAlias`.

**Independent Test**: `pnpm --filter @mbround18/wasm-loader test`: reject-then-resolve loader resolves on the second call; `init` invoked once across three concurrent callers.

### Tests for User Story 6

- [x] T055 [P] [US6] Write `packages/wasm-loader/src/lazy.test.ts`: three concurrent calls → one `load()` and one `default(wasmUrl)` call, same module instance; `load()` rejects once then resolves → second call succeeds and `load` was called twice; module without `default` → no init call; `wasmUrl` forwarded
- [x] T056 [P] [US6] Write `packages/wasm-loader/src/vite.test.ts` (temp dir; `pkgPath/package.json` absent → plugin `config()` returns alias `name → stubPath` and `console.warn` called once with both paths; present → no alias and `vite-plugin-wasm` plugin registered)

### Implementation for User Story 6

- [x] T057 [P] [US6] Implement `packages/wasm-loader/src/lazy.ts` (`createLazyWasm`) per research R5; T055 passes
- [x] T058 [US6] Implement `packages/wasm-loader/src/vite.ts` (`viteWasmAlias`, subpath export `"./vite"`, peer `vite@^8`, dep `vite-plugin-wasm`), `src/index.ts`; T056 passes; `check lint test` green
- [x] T059 [US6] Write `packages/wasm-loader/README.md`: `wasm-pack build --target web --profile wasm-release` for adopters, `createLazyWasm` + `viteWasmAlias` snippet, stub file convention

**Checkpoint**: All six packages unit-tested independently.

---

## Phase 9: Example web app and Playwright feature suites (integration of US1–US6)

**Purpose**: `apps/example-web` consumes every package via `workspace:*` and proves each story end to end against the real BFF (FR-016, FR-017, SC-006). One Playwright spec per feature area.

- [x] T060 Create `apps/example-web/package.json` (`@mbround18/example-web`, `private: true`, deps `react@^19`, `react-dom@^19`, `react-router@^7`, `urql@^5`, `graphql`, all six `@mbround18/*: workspace:*`; devDeps `vite@^8`, `@vitejs/plugin-react`, `@playwright/test`, `typescript`; scripts `dev`, `build`, `preview`, `check`, `lint`, `test` (Vitest, `passWithNoTests`), `e2e`), `tsconfig.json`, `index.html` (no inline scripts), `src/wasm-stub.ts` (typed stub exporting `validate(input: string): boolean` and `default: InitFn`)
- [x] T061 [P] Create `apps/example-web/vite.config.ts`: `defineConfig(({ command }) => mergeConfig(vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }), { plugins: [viteWasmAlias("@mbround18/example-wasm", "packages/example-wasm/pkg", "src/wasm-stub.ts")], build: { manifest: true } }))`
- [x] T062 [P] Create `apps/example-web/src/client.ts` (`store = createUnauthenticatedStore()`, `client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } , exchanges: [cacheExchange, urqlAuthExchange(store), errorExchange(...), fetchExchange] })`), `src/main.tsx` (urql `Provider`, `<AuthGate store fallback={<p>Redirecting to sign-in…</p>}>`, `React.lazy` routes `/` → `pages/Home`, `/wasm` → `pages/Wasm` under one `<Suspense>`), `src/pages/Home.tsx` (`useMe()` renders `displayName`; a "storm" button issues 10 concurrent `request(MeDocument)` calls for SC-006), `src/pages/Wasm.tsx` (`createLazyWasm(() => import("@mbround18/example-wasm"))` and renders `validate("x")` result)
- [x] T063 Create `apps/example-web/playwright.config.ts` (`definePlaywrightConfig({ featureAreas: ["smoke", "auth", "api", "wasm"], port: Number(process.env.PORT ?? 8080), command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist" })`) and `.e2e-env/default.env` (`BASE_URL=http://localhost:8080`, `PORT=8080`); confirm `apps/example-service` honours `--static-dir` with SPA fallback (005) and runs with the in-memory auth store and fake IdP from 006 for e2e
- [x] T064 [P] [US4] Write `apps/example-web/tests/e2e/smoke/render.spec.ts`: page loads at `/`, `<title>` present, no console errors, response for `/assets/*.js` has a `.br` sibling (`HEAD` request) and `dist/.vite/manifest.json` contains `vendor-react` and `vendor-urql` (read from disk in the test)
- [x] T065 [P] [US3] Write `apps/example-web/tests/e2e/auth/redirect.spec.ts`: anonymous visit to `/?x=1#y` → navigation ends at `/auth/login?return_to=%2F%3Fx%3D1%23y` (fake IdP page from 006 testkit) ; after completing the fake IdP flow the browser returns to `/?x=1#y` and `localStorage["mbr:signedInBefore"] === "1"`; the "storm" button on a session that was revoked server-side produces exactly one navigation to `/auth/login` (count `framenavigated` events) — SC-006
- [x] T066 [P] [US2] Write `apps/example-web/tests/e2e/api/query.spec.ts`: signed-in session; Home renders `displayName` from `/graphql`; the request was `POST` with `X-Requested-With: @mbround18/api-client` and `credentials` cookies (intercept with `page.route`); response carried `X-Contract-Hash` equal to `CONTRACT_SDL_HASH` imported from `@mbround18/contracts`
- [x] T067 [P] [US6] Write `apps/example-web/tests/e2e/wasm/lazy.spec.ts`: navigate to `/wasm`; the lazy route chunk loads; the stub result renders; no request for a `.wasm` file was made (stub path)
- [x] T068 Run `pnpm --filter @mbround18/example-web build` (CSP check passes, `.br` files emitted), then `pnpm e2e` locally; all four projects green; `pnpm e2e --project smoke` runs alone; record timings against SC-002
- [x] T069 Write `apps/example-web/llms.md` (worked wiring reference) and a short `apps/example-web/README.md`

**Checkpoint**: Every story verified end to end against the real BFF; CI `e2e` job green.

---

## Phase 10: Polish & Cross-Cutting Concerns

- [x] T070 [P] Write `packages/contracts/llms.md`, `packages/wasm-loader/llms.md`, `packages/api-client/llms.md`, `packages/auth-client/llms.md`, `packages/vite-config/llms.md`, `packages/playwright-config/llms.md`, `crates/mbr-contract-kit/llms.md` with the six 001 sections (Purpose, When not to use, Features, Environment, Wiring example, Test adapter — for TS packages "Test adapter" names the mocked `fetch`/`localStorage`/store helpers the package exports for tests)
- [x] T071 Run `make llms`; commit `llms.txt` / `llms-full.txt`; `make llms-check` green; verify every package and the kit appear in the index
- [x] T072 [P] Write `docs/guides/adopting-ts-packages.md` (git-dep pin, `server.deps.inline` for Vitest, `vite.config.ts`/`playwright.config.ts` three-liners) and `docs/guides/migration-nats-map-web.md` (SC-001 dry-run: files nats-map deletes — `export_bindings` test, `wasm` loader, `api.ts`, `AuthGate`, `vite.config.ts` chunks, `playwright.config.ts` — and the `workspace:*`/git lines it adds)
- [x] T073 [P] Add `CHANGELOG.md` entries under Unreleased for `mbr-contract-kit` and the six packages; update `README.md` (root) with the `packages/*` list and `CONTRIBUTING.md` (package checklist: skeleton shape, `llms.md`, tests before code, no `any`, exported constants, `bindings-check`)
- [x] T074 Security hardening pass: grep `packages/` for `credentials: "include"`, `dangerouslySetInnerHTML`, `eval`, `localStorage` writes outside `signed-in-before.ts`, and `any`; confirm `cspCheckPlugin` is on in example-web; confirm `.e2e-env/*.env` contains no secrets and is gitignored except `default.env`
- [x] T075 Run `make check` (now including `bindings-check`, `wasm-check`), `make web-check`, `make e2e`; run `quickstart.md` top to bottom on a clean clone; confirm CI green

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: no dependencies; T001 before T005; T002–T004 parallel.
- **Foundational (Phase 2)**: depends on Phase 1; T006 before T007/T008; T009 depends on T006 and on 010's example schema being merged; T010 depends on T009 and 010 `export-schema`; T011 after T008; T012 independent. **Blocks all stories.**
- **US1 (Phase 3)**: depends on Phase 2. Tests T013–T018 before T019–T025. T022 depends on T020 (canonical form fixed in Rust first, fixtures committed). T024 depends on T019, T022, T023.
- **US2 (Phase 4)**: depends on Phase 2 only (uses `graphql`, not generated contracts). T026–T028 before T029–T033. T032 depends on T030.
- **US3 (Phase 5)**: depends on US2 (`AccessError`, `createRequest`) and on US1 for `MeDocument` (T042 only). T034–T038 before T039–T044. T041 depends on T040.
- **US4 (Phase 6)**: depends on Phase 2 only. T045–T046 before T047–T049.
- **US5 (Phase 7)**: depends on Phase 2 only. T050–T051 before T052–T054.
- **US6 (Phase 8)**: depends on Phase 2 only. T055–T056 before T057–T059.
- **Example app (Phase 9)**: depends on all of US1–US6, 005 (`--static-dir`), 006 (BFF + fake IdP in example-service), 010 (`/graphql`). T060 before T061–T063; T064–T067 parallel after T063; T068 after all specs.
- **Polish (Phase 10)**: depends on Phase 9. T070 before T071; T072–T074 parallel; T075 last.

### User Story Dependencies

- **US1 (P1)**: foundation only.
- **US2 (P1)**: foundation only; independent of US1 at the unit level.
- **US3 (P2)**: US2 (error types, transport); US1 for the default `useMe` document.
- **US4, US5, US6**: foundation only; mutually independent.

### Within Each User Story

- Vitest/cargo tests written and failing before the implementation task they name.
- Constants and error types before transport; transport before urql/React adapters.
- README written only after `check lint test` is green for the package.

### Parallel Opportunities

- Phase 1: T002, T003, T004 together.
- Phase 2: T007, T008, T010 (after T009), T011, T012 together.
- After Phase 2: US1, US2, US4, US5, US6 can all start in parallel; US3 after US2.
- Within each story every `[P]` test task runs together, then `[P]` implementation tasks.
- Phase 9: T064–T067 together once T063 is done.

---

## Parallel Example: User Story 2

```bash
# Tests first, in parallel:
Task: "Write packages/api-client/src/request.test.ts"
Task: "Write packages/api-client/src/lite.test.ts"
Task: "Write packages/api-client/src/document.test.ts + urql.test.ts"

# Then implementation, constants/errors in parallel with document/lite:
Task: "Implement packages/api-client/src/constants.ts and errors.ts"
Task: "Implement packages/api-client/src/document.ts and lite.ts"
# then request.ts, then urql.ts
```

---

## Implementation Strategy

### MVP First (User Stories 1 and 2)

1. Phase 1 Setup, Phase 2 Foundational.
2. Phase 3 US1: `make bindings-check` and `make wasm-check` green; contracts package committed.
3. Phase 4 US2: `@mbround18/api-client` green.
4. **STOP and VALIDATE**: a script using `request(MeDocument, {})` against a running `example-service` returns typed data; a stale `contract-hash.ts` fails `make check`.

### Incremental Delivery

1. MVP (US1 + US2) → commit, CI `bindings` job green.
2. US3 auth-client → commit.
3. US4 vite-config, US5 playwright-config, US6 wasm-loader → one commit each (independent).
4. Phase 9 example-web + four Playwright projects → CI `e2e` job green (SC-006 verified).
5. Phase 10 llms fragments, guides, CHANGELOG → `make llms-check` green; feature done.

### Parallel Team Strategy

After Phase 2: Developer A takes US1 then US3; Developer B takes US2 then US4; Developer C takes US5 then US6; everyone converges on Phase 9.

---

## Notes

- `[P]` tasks touch different files and have no unmet dependency.
- Commit after each task or logical group, signed via the `gitops` MCP server; one story per PR is the preferred granularity.
- Never hand-edit `packages/contracts/schema.graphql`, `src/generated*`, or `src/contract-hash.ts`; run `make bindings`.
- The passkeys subpath (T038, T043) is a planning-time extension of FR-010 (see research R7); it can be dropped without affecting any other task.
- Verification slice while iterating: `pnpm --filter <pkg> check lint test` for the package touched; `cargo test -p mbr-contract-kit --all-features` for the kit; `make bindings-check` whenever `example-contracts` or `schema.graphql` changes; full `make check web-check e2e` once per batch.

## Deviations

- **Phase 1 versions:** the latest majors on the registry on 2026-11-06 are used instead of the ones the plan named, following "prefer what's current". TypeScript is `~6.0.3`, not 5.9 and not 7.0, because `typescript-eslint` 8.72 requires `<6.1`. Vitest is 5, ESLint 10, `graphql` 17, `@urql/core` 6 (urql 5's peer), `@simplewebauthn/browser` 14, `dotenv` 18, `@vitejs/plugin-react` 6, `@graphql-codegen/cli` 7, `react-router` 8 and `@types/node` 24 (Node 24 LTS floor; the box runs Node 26 and pnpm 12.4.2, the root `packageManager`).
- **T003:** each package's `tsconfig.json` sets `jsx: react-jsx` and `types: ["node"]`; the 001 `tsconfig.base.json` is unchanged. `apps/example-web/package.json` and `tsconfig.json` are created in Phase 1 with every dependency the app needs, so a single `pnpm install` and lockfile cover all the parallel work.

## Deviations (CI)

- **T011:** the 010 `wasm` job became `bindings` (`make web-install bindings-check wasm-check`) rather than a second job running `wasm-check` twice. Node is 26 (the current active LTS, matching local) in `web`, `bindings` and `e2e`, not 24. `upload-artifact` is pinned to v7.0.1 by SHA.

## Deviations (presets)

- **Vite 8.3 / Rolldown 1.2 chunk API (T048):** the types confirm `build.rolldownOptions.output.codeSplitting.groups` (`Rolldown.CodeSplittingGroup`, `test: RegExp`), as R8 says. `build.rollupOptions` and `output.advancedChunks` are deprecated aliases, and Rolldown ignores `manualChunks` when `codeSplitting` is set. A real `vite build` in a temp dir emits `vendor-react-*.js` and `vendor-urql-*.js`, and the manifest names them. Group regexes come from the `VENDOR_GROUPS` package lists through `packagesToRegex`. In those lists `@scope/*` and `name-*` are wildcards, so `@urql/*` and `d3-*` replace the contract's hand-written regexes. The extra `packagesToRegex` export is additive.
- **Relative imports carry `.ts` (all three presets):** `vite.config.ts` and `playwright.config.ts` load these packages, and Vite 8 warns that extensionless relative imports are unsupported by `configLoader: 'native'`, which will become the default. Each package's `tsconfig.json` adds `allowImportingTsExtensions: true` (all of them are `noEmit`). A real build passes with both `--configLoader native` and the default bundle loader, without warnings.
- **brotliPlugin (T047):** compresses files *strictly larger* than `minSize` (1024). In the real build, small route chunks such as a 90 B `page-*.js` get no `.br`. T064's check "a `.br` for every `.js`/`.css`" must therefore be limited to files over 1 KiB. Files are walked with `readdir({ recursive: true })`. Compression uses async `zlib.brotliCompress` with `BROTLI_PARAM_SIZE_HINT`. `closeBundle(error)` returns early when the build failed. Before this change it logged `0 files` after a failed build. `brotliDir()` is exported for tests.
- **cspCheckPlugin (T047):** `enforce: "post"` plus `generateBundle.order: "post"`, so it runs after Vite's HTML plugin has emitted `index.html`. A real build with `onclick=` fails with `CSP check failed in index.html: inline event handler (on*=)`. All reasons found in a file are joined with `; `, and the error is raised once, for the first offending file. A function-valued `assetsInlineLimit` also fails the check. `findCspViolations()` is exported.
- **Peers (T048/T053/T058):** the peer and dependency ranges are the Phase 1 ones: `vite ^8.3.6`, `@vitejs/plugin-react ^6.2.1`, `@playwright/test ^1.65.0`, `dotenv ^18.0.9`, `vite-plugin-wasm ^3.6.0`. The ranges the tasks named (`^5`, `^1.50`, `^16`) are not used. No dependency lists changed. `@mbround18/wasm-loader` gains the `"./vite"` subpath export.
- **dotenv 18 (T052):** published as CJS only. Named ESM imports of `config` work on Node 26. `quiet: true` is passed, because dotenv 17 and later log a line on every load. `loadE2eEnv` takes a third `env` argument (default `process.env`, passed through to dotenv's `processEnv`), so tests never mutate the process environment. It rejects project names outside `[A-Za-z0-9_-][A-Za-z0-9._-]*` (no `../`, no separators, no leading dot), and an empty `E2E_PROJECT` counts as unset.
- **definePlaywrightConfig (T053):** example-service (`mbr-config` `ListenArgs`/`StaticDirArgs`) accepts `--port`/`PORT` and `--static-dir`/`STATIC_DIR`, but it has **no `--strictPort`**, and clap rejects unknown flags. The contract's `"<command> --strictPort --port <port>"` would therefore fail T063. Three new options handle this. `strictPortFlag?: boolean` defaults to `true`, and `false` emits `<command> --port <port>`; the Rust bind already fails on a busy port. `cwd?: string` maps to `webServer.cwd`. Playwright runs the command from the config directory, so `--static-dir apps/example-web/dist` needs `cwd: "../.."`, or else `--static-dir dist`. `envDir?: string` defaults to `.e2e-env`. `webServer` also sets `stdout`/`stderr: "pipe"`, as the contract specifies. For T063 the example-web config should be `{ featureAreas, port, command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist", strictPortFlag: false, cwd: "../.." }`.
- **defineProjects (T053):** `gpu: "angle"` args go to Chromium projects only, because Firefox and WebKit reject Chromium flags. Other browsers get `launchOptions.args: []`. An empty `browsers` list counts as `["chromium"]`. A Playwright 1.65 `--list` run confirms that the `@serial` routing works.
- **wasm-loader (T057/T058):** `createLazyWasm` calls `init({ module_or_path: wasmUrl })` instead of R5's positional `init(wasmUrl)`, which current wasm-bindgen marks deprecated and warns about. With no `wasmUrl` it calls `init()`. The cache resets only when the *current* attempt fails (`loading === attempt`). Vite 8 runs `sortUserPlugins` before `runConfigHook`, so a plugin returned from `config()` is ignored. For that reason `viteWasmAlias(name, pkgPath, stubPath, { root? })` decides when it is **called** and returns **`Plugin[]`**, not the data model's `Plugin`. If `pkg/package.json` exists it returns `[vite-plugin-wasm]`; otherwise it returns `[mbround18:wasm-alias]`, whose `config()` sets the alias and warns once. Spread the result: `plugins: [...viteWasmAlias(...)]` (`mergeConfig` also accepts the array). Relative paths resolve against `process.cwd()`. `vite-plugin-wasm` 3.6 types `wasm()` as `any`, so the result is cast to `Plugin`.
- **T070 (presets part):** `packages/{vite-config,playwright-config,wasm-loader}/llms.md` are written with the six sections. They were validated against the `xtask` fragment rules with an equivalent script, because `cargo run -p xtask` currently fails on the in-progress `mbr-contract-kit` manifest (`tests/zz_gen.rs` missing). The root `llms.txt` and `llms-full.txt` must be regenerated (`make llms`) once that is fixed. T070 stays open for the other packages.

## Deviations (api/auth clients)

The 006 server (`crates/mbr-auth-*`) is the source of truth. Where the spec and the server disagree, the clients follow the server.

### Mismatches between the spec and the server

| Topic | Spec | Server (what the clients follow) |
|---|---|---|
| Error body | `{"error":"unauthenticated","loginUrl"}` | `{ error: <message>, code, requestId?, loginUrl? }`, or RFC 9457 `{ type, title, status, code, detail }` |
| GraphQL `extensions.code` | `UNAUTHENTICATED` | the ApiError code in lowercase (`unauthenticated`) |
| Removing the last credential | 403 | 409 `last_credential` |
| Rename a passkey | `{id, nickname}` sent to `/passkeys` | `PATCH /auth/passkeys/{credentialId}` with `{nickname}` |
| Delete a passkey | `{id}` sent to `/passkeys` | `DELETE /auth/passkeys/{credentialId}` |
| `PasskeySummary` | `id`, nullable `nickname` | `credentialId`, `nickname: string`, `lastUsedAt`, `transports`, `backupEligible`, `backupState`, `counterSupported`, `cloned`, `aaguid` |
| `POST /auth/logout` | JSON response | 303 to the IdP end-session URL |
| `/auth/recovery/regenerate` | not in the spec | exists |
| `X-Requested-With` | — | not checked; CSRF is Origin, plus an optional `x-csrf-token` |

How the clients handle each one:
- **Error body:** `ProblemBody` has a normalised `code` field. It comes from `code`, else `error`, else the HTTP status. The legacy `{error: code}` form is still accepted.
- **GraphQL code:** both spellings are accepted (`isUnauthenticatedCode`).
- **Last credential:** this surfaces as `HttpError`, with `body.code` set to `last_credential`.
- **Logout:** `signOut` sends `redirect: "manual"` and treats the opaque redirect as success, so the IdP end-session redirect is not followed. A 401 also counts as success.
- **Recovery codes:** `regenerateRecoveryCodes()` was added for the regenerate route.
- **Marker header:** it is still sent, to force a preflight.

### api-client additions
- `HttpError.body` holds the parsed problem body.
- `apiClientOptions()` is exported.
- `DEFAULT_LOGIN_URL`, `isSameOriginPath`, `isUnauthenticatedCode` and `GRAPHQL_UNAUTHENTICATED_CODE` are exported.
- `./internal` exports `transport`, for auth-client's GET, PATCH and DELETE routes.

### api-client behaviour
- **Login URL:** a 401 `loginUrl` is sanitised to a same-origin path. Anything else becomes `/auth/login`.
- **`request()` request id:** `GraphQLError.requestId` comes from the response's `X-Request-Id`, or `""`.
- **Contract hash:** a missing `X-Contract-Hash` triggers no event.
- **Opaque redirects:** a 2xx or `opaqueredirect` response is returned unchanged.
- **`Accept` header:** it is `application/graphql-response+json, application/json`, with no multipart or SSE.

### auth-client
- **Store:** it has `lastLoginUrl`, so a gate that mounts after a signal still redirects. `signal()` clears the `signedInBefore` hint.
- **`<AuthGate>`:** it skips the redirect when `location.pathname` is already the login path.
- **`signInHref`:** it throws `RangeError` for a `loginUrl` that is not a same-origin path, as well as for an off-origin `location`.
- **Passkeys:** they use `noopEvents`, so a 401 `invalid_credential` or `invalid_recovery_code` never triggers the sign-in redirect.
- **`fetchSession()`:** `./passkeys` adds this (`GET /auth/me`) as the REST alternative to `useMe`. `useMe` itself takes a typed document only.
- **`useMe` default document:** the local `MeDocument` is `query Me { me { id displayName signedInAt } }`, with `// TODO(012): switch to @mbround18/contracts MeDocument`. When this was written, `@mbround18/contracts` exported no `MeDocument` and `schema.graphql` had no `me` field.
- **READMEs:** they reference `CONTRACT_SDL_HASH` from `@mbround18/contracts`, as T033 requires. That export is not there yet.

### Versions
- `@simplewebauthn/browser` 14: the API is unchanged from 13 (`startRegistration({ optionsJSON })` and `startAuthentication({ optionsJSON, useBrowserAutofill })`). The server unwraps `publicKey`, so the inner options go to `optionsJSON` directly.
- graphql 17, `@urql/core` 6, urql 5 and graphcache 9 work with no changes.
- Test note: the mock urql client for `useMe` must keep its source open (`concat([fromValue(r), never])`). If the source ends, urql clears `error`.
- Test note: Node 26 logs an `ExperimentalWarning` that `localStorage` is unavailable in node-env tests that call `store.signal`. It is harmless, because hint access is wrapped in try/catch.

## Deviations (kit/contracts)

- **Workspace:** root `Cargo.toml` gained `exclude = ["apps/example-web"]`. The `apps/*` glob matched the pnpm app, so every cargo command failed with "failed to read apps/example-web/Cargo.toml". `apps/example-service/contracts` is listed in `members` explicitly.
- **T006 dependencies:**
  - `tsify` 0.5 (the `js` feature) replaces `tsify-next`, which has merged back upstream.
  - `ts-rs` is 12.
  - The `graphql` feature reuses 010's `mbr-graphql-axum/contract`, so it needs no direct `async-graphql-parser` or `sha2` dependency.
- **T009 types:**
  - `example-contracts` holds `Me`, `Note` and `PublicFlags`, not `Me`/`Item`/`Flag`. The SDL must stay byte-identical, and it has no `me`, `Item` or `Flag`.
  - `Me` mirrors the REST `/api/me` JSON (`userId`, `email`, `displayName`, `roles`). `PublicFlags` mirrors `/api/flags`.
  - `Note` moved here as a `SimpleObject` with identical docs. `make schema-check` passes, and `schema.graphql` is unchanged.
  - The `/api/me` and `/api/flags` handlers now return these types, and the JSON shape is unchanged.
  - The required list is `["Me", "Note", "PublicFlags"]`.
  - No `#[ts(export)]` (see T019).
- **T010:** done by 010. `build.rs` `sdl_hash`, `/graphql/schema-hash` and `X-Contract-Hash` (`.schema_hash(env!("CONTRACT_SDL_HASH"))`) already existed. Nothing was duplicated, and `schema.graphql` was not regenerated.
- **T019 (`export_ts`):** it does not call `export_all_into`. ts-rs keeps a process-wide `EXPORT_PATHS` set, which silently skips a second export to the same path and merges same-name types into one file. Instead, `export_ts` walks the `TypeVisitor` graph itself and calls `export_to_string`. It detects collisions by `type_name` (including against `index.ts` and `constants.ts`). It keeps no global state. `ExportConfig` is a builder (`new().required(..).constant(..)`) and is taken by reference. `Report` also lists `types`.
- **T020/T014 (canonical form):**
  - One Rust implementation: 010's fact-line `CanonicalSdl` (specs/010-graphql-flags/contracts/schema-export.md). The printed form in contracts-package.md §Canonical SDL is not used.
  - The golden files are `*.canonical.txt` (fact lines) plus `.sha256`.
  - A fifth fixture, `values.graphql`, covers default-value literals.
  - `described.graphql` has no description on the `schema` block, because `async_graphql_parser` rejects one.
  - `mbr-graphql-axum::build::sdl_hash` is unchanged, and the kit re-exports it.
  - The frozen hash `154a…aacf9b` belongs to 010's `crates/mbr-graphql-axum/tests/fixtures/base.graphql`, not to `schema.graphql`. `schema.graphql` hashes to `6b444ed9…85e41b`.
  - The TS test asserts both. `example-contracts/tests/contract_hash.rs` asserts that the TS-written `contract-hash.ts` equals the Rust hash.
- **T022:**
  - `sdlHash` is async and uses WebCrypto (`crypto.subtle`), not `node:crypto`, so it also runs in browsers. It is exported from the `./canonical` subpath, not the root entry.
  - The script runs as `node scripts/contract-hash.ts`, because Node 26 strips types without a flag.
  - Float defaults match Rust only for plain decimals: Rust prints through serde_json/ryu, so exponent forms such as `1e21` can differ. No such default exists in the schema.
- **T023:**
  - Codegen uses `ignoreNoDocuments: true`.
  - `apps/example-web/src/queries/me.graphql` was not created. The schema has no `me` field, so the document would fail validation, and the file belongs to the example-web agent. As a result there is **no `MeDocument`** yet. To unblock it, add a `me: Me` query with the session in the GraphQL context in example-service, then run `make schema-bless && make bindings`. Left unchecked.
  - The packages were already installed (cli 7, graphql 17).
  - `defineCodegen` is exported from the `./codegen` subpath.
- **T024:** `index.ts` re-exports `Note` explicitly from `generated/schema`, because both sides define it. GraphQL wins on a name clash, and the ts-rs type stays reachable via `./generated-ts`. The generated files are left for the caller to commit.
- **T008:**
  - 010's `wasm-check` was folded into `bindings.mk`'s single `wasm-check`. The root sets `WASM_CRATES := mbr-contract-kit example-contracts mbr-graphql-axum mbr-flags`, and the new `WASM_FEATURES_<crate>` hook supplies `--features` (`wasm`, `wasm`, `contract`, none). It runs `cargo check` instead of 010's `cargo build`.
  - `BINDINGS_PATHS` includes `schema.graphql` (data-model.md).
  - `CONTRACTS_NAME` was added.
- **T012:** `xtask llms` already discovered `packages/*`. It now also discovers pnpm apps (`apps/*/package.json` with `llms.md` and no `Cargo.toml`) as Apps. The fixtures are `apps/web` (listed) and `apps/silent-web` (no fragment, skipped).
- **Deferred:**
  - T018 (the temp-checkout `bindings_mk` test) was not written. Instead, `make bindings` was run twice with byte-identical output, and `make bindings-check` correctly exits 1 while the generated files are untracked.
  - T025 stays open until the generated files are committed (then `bindings-check` is clean) and T018 exists. The README is written.
  - T070: only the `contracts` and kit `llms.md` files were done.

## Deviations (polish)

- T018 is a Rust integration test, `crates/mbr-contract-kit/tests/bindings_mk.rs`, marked `#[ignore]` (needs cargo, pnpm with a filled store, git and the wasm32 target). Run it with `cargo test -p mbr-contract-kit --all-features -- --ignored bindings`; there is no `make test-mk` target. It copies the working tree into a temp dir, runs `pnpm install --offline`, `git init`, and commits a fresh `make bindings` as the baseline, so it does not depend on the real checkout's generated files. `make test-integration` (`--ignored` across the workspace) now runs it too.
- `bindings-check` semantics as shipped: an uncommitted edit to a generated file (the task's `echo // >> contract-hash.ts`) is regenerated away and the check passes. Only a stale file that is committed fails, and then `make` exits 2 (the recipe exits 1) with "generated files differ from the commit". The test asserts both.
- T025: `make wasm-check` passed in the real checkout. `make bindings-check` was run only inside the T018 temp checkout, because in the real checkout it rewrites generated files another agent was editing. The kit README now documents the shipped targets and variables.
- T072, git dependencies: pnpm 12.4.2 cannot install `@mbround18/api-client` or `auth-client` from git alone, because their `workspace:*` dependency on other `@mbround18/*` packages does not resolve ("Cannot resolve package from workspace"). Consumers need `overrides` for `@mbround18/contracts` and `@mbround18/api-client` in `pnpm-workspace.yaml` plus `blockExoticSubdeps: false`. `pnpm.overrides` in `package.json` did not help. Verified offline with a `git+file://` spec; the adopting guide documents it.
- T072, SC-001 dry run: partially met. Three nats-map files are deleted (236 lines) and six shrink, but the migration also adds dependency lines, overrides, an `export_bindings` test and a `contract-hash` script. Gaps: no subscription transport in `api-client`, the fixed scalar map in `defineCodegen`, `bindings.mk` requiring a `contract-hash` script, and no `webServer.env` or retries option in `definePlaywrightConfig`. Edited-file figures are estimates, since nothing was applied to nats-map.
- The guides use the repository name `mbround18-shared` (workspace `repository`, README, `adopting-a-crate.md`). `quickstart.md` and `research.md` were corrected to `mbround18-shared` in T074.
- `make llms-check` fails on `llms-full.txt` drift from the concurrent edit to `packages/auth-client/llms.md` (`MeDocument` re-export). This task touched no `llms.md` and did not run `make llms`.

## Deviations (example-web)

- **GraphQL `me` (T023/T062):** `example-service` now serves a nullable `me: Me`. It returns `example_contracts::Me` (`userId email displayName roles`), the same view as `GET /api/me`, through the new shared `auth::me_from_session`. The `{ id displayName signedInAt }` shape in T023 never existed on the server, so `apps/example-web/src/queries/me.graphql` selects the `Me` fields instead.
  - Login off: `me` is `null` with no error, so there is no redirect loop to a missing `/auth/login`.
  - Login on with no session (or a revoked one): `null` plus an error whose `extensions.code` is `UNAUTHENTICATED`. It is upper-case because 010's `classify` upper-cases codes, and api-client accepts both spellings.
  - A session of another scope gets `forbidden`/`insufficient_scope`.
  - Plumbing: `schema::router_with_auth(flags, Option<&AuthState>)` adds `PrincipalLayer` and a `SessionContext` `RequestContext`, which copies `CurrentPrincipal` and `Arc<Session>` into the GraphQL request data. `schema::router(flags)` stays the login-off form.
  - `mbr-errors` gained its existing `graphql` feature in example-service, so that `ApiError` becomes a GraphQL error with `code`.
  - `/graphql` is still outside `CsrfLayer`. This is unchanged and only reported.
- **SDL hash:** `CONTRACT_SDL_HASH` changed from `6b444ed952ced19748f5f7b7a6969e0424c4ccd972e85dd0c26a5626b485e41b` to `0c5e2d560a687cb668669e362fc6cb8b8bed59a5e1c79abe30ec080113b24843`. `make bindings-check` reports a diff until the regenerated `packages/contracts` files are committed.
- **`@mbround18/contracts`:** `index.ts` re-exports `Me` explicitly from `generated/schema`, as it already did for `Note`, because both sides now define it. **auth-client:** `use-me.ts` drops its local document. It re-exports the contracts `MeDocument`, and `Me = NonNullable<MeQuery["me"]>`.
- **T060:** example-web keeps its existing dependency set (react-router 8, graphql 17, no `typescript` devDependency; `tsc` comes from the root). Nothing was added.
  - `tsconfig.json` adds `allowImportingTsExtensions` (the preset packages import `./x.ts`), `vite/client` types, and a `paths` entry that points `@mbround18/example-wasm` at `src/wasm-stub.ts` for type-checking.
  - No `preview`/`e2e` scripts were added: `pnpm e2e` / `make e2e` at the root already build and run Playwright.
  - `vitest.config.ts` excludes `tests/e2e/**`.
  - `public/favicon.svg` avoids a 404 console error.
- **T061:** `viteWasmAlias(..., "../../packages/example-wasm/pkg", "src/wasm-stub.ts", { root: import.meta.dirname })`. `packages/example-wasm` does not exist, so the stub is always used. The stub exports `isStub` so the page can say which module ran.
- **T062:** the client uses `createApiClient`'s default exchanges (`cacheExchange`, `errorExchange(events)`, `fetchExchange`). Adding `urqlAuthExchange(store)` as well would signal the store twice per error.
  - The storm uses the lite `request(MeDocument)` over the same hardened transport (`liteFetch`). Because the lite client has no exchange, Home maps a GraphQL `UNAUTHENTICATED` to `store.signal`.
  - Sign-out calls `signOut()` (a fetch POST) and then shows "Sign in again". A native `<form action="/auth/logout">` would follow the 303 to the IdP, but the CSP `form-action 'self'` blocks redirects to another origin. `fetch` with `redirect: "manual"` hides `Location`. So the IdP session is not ended. That is harmless with the fake IdP and is documented.
- **T063 (test infrastructure, not product code):** `playwright.config.ts` spreads the preset and overrides `webServer` with an array:
  1. `cargo run -q -p example-service --example fake_idp`, a new dev-only example over `mbr-auth-testkit`'s wiremock issuer. `wiremock` was added to that dev-dependency's features; it was already locked, and `Cargo.lock` is unchanged. Its `wait.stdout` named group `oidc_issuer` becomes `process.env.OIDC_ISSUER`.
  2. The preset's service command with `OIDC_CLIENT_ID=test-client`, `OIDC_CLAIMS_PRESET=generic`, `PUBLIC_ORIGIN=http://localhost:$PORT`, and a 180 s timeout for a cold `cargo run`.
  - `.e2e-env/default.env` sets `PORT=18080` (not 8080), and the config calls `loadE2eEnv` before reading `PORT`.
- **T064:** the `.br` check skips files of 1 KiB or less. **T065:** the storm counts navigation *requests* to `/auth/login` (`page.on("request")`), not `framenavigated`, because redirect hops never commit a frame. The fake IdP signs straight back in, so the test ends on `/` signed in. Revocation is real: save the cookies, POST `/auth/logout` with `x-csrf-token`, then restore the dead cookies.
- **T068 timings (warm cargo build, local):** `make e2e` took 6 s wall (8 tests, 3.3 s Playwright). `pnpm e2e --project smoke` took 5 s (3 tests). `--repeat-each 5` passed 40/40. A cold run adds the `cargo build` of example-service and the example. The `vendor-react` chunk (254.7 kB) trips the preset's 250 kB warning, which is a warning only.
- **Playwright browsers:** 1.65 needs `chromium_headless_shell-1254`; it was fetched with `pnpm exec playwright install chromium` (no `--with-deps`).
- **T074:** the greps were clean (no `credentials: "include"`, `dangerouslySetInnerHTML`, `eval` or stray `localStorage` writes; `cspCheckPlugin` is on). Two gaps were fixed: `.e2e-env/*.env` is now gitignored except `default.env`, and `mbr-graphql-axum` parsed any non-multipart body as JSON, so a cross-site `text/plain` form post (a CORS simple request) could reach a mutation, mitigated only by the SameSite=Lax session cookie. `POST` now requires `application/json` or `application/*+json` (415 otherwise, including a missing type), and multipart uploads need `apollo-require-preflight` or `x-requested-with` (400 otherwise). Tests: `tests/errors.rs` and the new `tests/upload_csrf.rs` (feature `upload`). Not fixed: the WebSocket handshake has no Origin check (cross-site WebSocket hijacking is mitigated by SameSite=Lax, which keeps the cookie off cross-site handshakes); `/graphql` stays outside `CsrfLayer` by design, since the content-type rule now forces a preflight.
- **T075:** `make check` (with `bindings-check` and `wasm-check`), `make web-check` and `make e2e` (8 tests) pass locally after T074. Not done: the clean-clone `quickstart.md` run (it installs from a git tag that is not pushed yet) and CI green (nothing is pushed; the CI e2e job and its `playwright install --with-deps` are unverified). The only warnings are the existing dead-code warnings in `mbr-auth-oauth`'s featureless build.
