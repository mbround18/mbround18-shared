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

- [ ] T006 Create `crates/mbr-contract-kit/Cargo.toml` (workspace-inherited package fields and lints, `[features] default = []`, `graphql = ["dep:mbr-graphql-axum", "mbr-graphql-axum/contract", "dep:async-graphql-parser", "dep:sha2"]`, `ts = ["dep:ts-rs"]`, `wasm = ["dep:tsify-next", "dep:wasm-bindgen", "dep:serde-wasm-bindgen"]`, `[target.'cfg(target_arch = "wasm32")'.dependencies] uuid = { features = ["js"] }, getrandom = { features = ["wasm_js"] }` gated under `wasm`) and `src/lib.rs` with `#![forbid(unsafe_code)]`, crate docs describing the feature convention and the manifest block, `mod error; pub use error::{Error, Result};`
- [ ] T007 [P] Create `crates/mbr-contract-kit/src/error.rs` (`#[non_exhaustive] thiserror::Error` enum `Io`, `MissingRequired(Vec<String>)`, `BigIntEmitted { file }`, `FileCollision { file, types }`, `Ts(String)`, `Sdl(String)`; `pub type Result<T>`)
- [ ] T008 [P] Create `crates/mbr-contract-kit/mk/bindings.mk` implementing `contracts/contracts-package.md` (`BINDINGS_CRATES`, `WASM_CRATES`, `CONTRACTS_PKG`, `BINDINGS_PATHS` variables; targets `bindings`, `bindings-check`, `wasm-check` with `## ` help annotations); add `include crates/mbr-contract-kit/mk/bindings.mk` to the root `Makefile`, extend `check: ... bindings-check wasm-check`, add `e2e` target (`pnpm e2e`), and update `specs/001-workspace-foundation/contracts/makefile-targets.md` table with the three new targets
- [ ] T009 Create `apps/example-service/contracts/Cargo.toml` (`name = "example-contracts"`, `publish = false`, `crate-type = ["rlib"]`, `[features] default = []`, `graphql = ["mbr-contract-kit/graphql", "dep:async-graphql"]`, `ts = ["mbr-contract-kit/ts", "dep:ts-rs"]`, `wasm = ["mbr-contract-kit/wasm"]`) and `src/lib.rs` moving the 010 example schema's data types (`Me { id: Uuid, display_name: String, signed_in_at: DateTime }`, `Item`, `Flag`) here with `#[derive(Serialize, Deserialize)]`, `#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]`, `#[cfg_attr(feature = "graphql", derive(async_graphql::SimpleObject))]`; `src/constants.rs` with `pub const MAX_PAGE_SIZE: u32 = 100;` and `pub const SESSION_COOKIE_NAME`; add the crate to the workspace `members` and as a dependency of `example-service` (`graphql` feature); `cargo check -p example-contracts --target wasm32-unknown-unknown --no-default-features` passes
- [ ] T010 [P] Create `packages/contracts/schema.graphql` by running `cargo run -q -p example-service -- export-schema --out packages/contracts/schema.graphql` (010 FR-007); create `apps/example-service/build.rs` using 010 `sdl_hash("../../packages/contracts/schema.graphql")` if 010 did not already, and `apps/example-service/src/main.rs` adds `SetResponseHeaderLayer::overriding(HeaderName::from_static("x-contract-hash"), HeaderValue::from_static(env!("CONTRACT_SDL_HASH")))` on the `/graphql` router
- [ ] T011 Extend `.github/workflows/ci.yml` and `templates/ci.yml` (keep them diff-identical per 001 `templates-check`): `web` job runs `make web-install web-check`; new `bindings` job runs `make bindings-check wasm-check` (needs toolchain, rust-cache, pnpm, node, wasm32 target); new `e2e` job (needs `web`, `test`) installs Playwright chromium (`pnpm exec playwright install --with-deps chromium`), runs `make e2e`, uploads `apps/example-web/playwright-report` on failure; update `specs/001-workspace-foundation/contracts/ci-jobs.md`
- [ ] T012 [P] Verify `apps/xtask` (001) enumerates `packages/*/package.json` and `apps/example-web/llms.md`; if it keys on `Cargo.toml` only, extend `apps/xtask/src/llms.rs` to read `name` from `package.json` and add a fixture package to `apps/xtask/tests/fixture_workspace/packages/demo/`; failing test first in `apps/xtask/tests/llms.rs`

**Checkpoint**: `cargo check --workspace`, `make wasm-check`, `pnpm -r check` all green; `schema.graphql` committed; CI jobs defined.

---

## Phase 3: User Story 1 - Backend author publishes typed contracts to the frontend (Priority: P1) 🎯 MVP

**Goal**: `export_ts`, canonical SDL hash, two-output codegen, `make bindings` / `bindings-check` / `wasm-check` all working end to end for `example-contracts` → `@mbround18/contracts`.

**Independent Test**: Delete `packages/contracts/src/generated-ts/`, `src/generated/`, `src/contract-hash.ts`; `make bindings` regenerates them byte-identically (`git status --porcelain` empty); edit one by hand → `make bindings-check` exits 1 naming it.

### Tests for User Story 1

> Write these first; confirm they fail before T019–T025

- [ ] T013 [P] [US1] Write `crates/mbr-contract-kit/tests/export_ts.rs` with fixture types (`#[derive(Serialize, TS)] struct Big { n: u64 }`, `Nested`, two types that both `#[ts(rename = "Dup")]`): cases — out dir pre-seeded with `stale.ts` is cleaned; `index.ts` lists `export type * from "./Big";` sorted; `constants.ts` renders `export const X = 1 as const;`; `required: ["Missing"]` → `Error::MissingRequired(["Missing"])`; `bigint` never appears in any file; the `Dup` pair → `Error::FileCollision`; `Report.files` sorted and complete (`--features ts`)
- [ ] T014 [P] [US1] Create golden fixtures `crates/mbr-contract-kit/tests/fixtures/contract-hash/{basic,reordered,described,extended}.graphql` (reordered = basic with fields/types shuffled; described = basic plus descriptions and `@deprecated`; extended = basic split with `extend type`) and write `crates/mbr-contract-kit/tests/canonical.rs` asserting `canonical_sdl` output equals `*.canonical.graphql` and `sdl_hash_str` equals `*.sha256`, with `reordered`/`described`/`extended` hashes equal to `basic` (`--features graphql`); compute the `.sha256` values once by hand from the canonical text with `sha256sum` and commit them
- [ ] T015 [P] [US1] Write `packages/contracts/src/canonical.test.ts` loading the same fixtures via `../../../crates/mbr-contract-kit/tests/fixtures/contract-hash/` and asserting `canonicalSdl()` and `sdlHash()` match the `.canonical.graphql` / `.sha256` files
- [ ] T016 [P] [US1] Write `packages/contracts/src/generated.test.ts`: scans `src/generated-ts/**` and `src/generated/**` for the tokens `bigint` and `: any` / `<any>` (zero hits), asserts `CONTRACT_SDL_HASH` matches `/^[0-9a-f]{64}$/` and equals `sdlHash(readFileSync("schema.graphql"))`, asserts `generated-ts/index.ts` exports `Me`, `Item`, and `constants.ts` exports `MAX_PAGE_SIZE`
- [ ] T017 [P] [US1] Write `apps/example-service/contracts/tests/export_bindings.rs`: `export_ts::<example_contracts::Bindings>(Path::new("../../../packages/contracts/src/generated-ts"), ExportConfig { required: &["Me", "Item", "Flag"], constants: vec![("MAX_PAGE_SIZE", json!(MAX_PAGE_SIZE)), ("SESSION_COOKIE_NAME", json!(SESSION_COOKIE_NAME))] })` succeeds and the report lists at least 5 files (`--features ts`)
- [ ] T018 [P] [US1] Write `crates/mbr-contract-kit/tests/bindings_mk.rs` (or a shell test `crates/mbr-contract-kit/mk/bindings_test.sh` invoked from `make test-mk`): in a temp git checkout, `make bindings-check` passes clean, exits 1 after `echo // >> packages/contracts/src/contract-hash.ts`, and `make wasm-check WASM_CRATES=example-contracts` passes

### Implementation for User Story 1

- [ ] T019 [US1] Implement `crates/mbr-contract-kit/src/export_ts.rs` (`ExportConfig`, `Report`, `export_ts`): remove `*.ts` in `out_dir`, `ts_rs::Config::new().with_large_int("number").with_out_dir(out_dir)` + `export_all_into`, detect collisions by tracking `(file, type path)` before writing, write `index.ts` and `constants.ts`, scan outputs for `bigint`, check `required`; T013 and T017 pass
- [ ] T020 [P] [US1] Implement `crates/mbr-contract-kit/src/contract.rs`: re-export 010's `assert_sdl_matches`, `bless_or_assert`; implement `canonical_sdl` on `async_graphql_parser` AST and `sdl_hash_str` exactly per `contracts/contracts-package.md` §Canonical SDL; T014 passes; coordinate with 010 so `mbr-graphql-axum::build::sdl_hash` calls `canonical_sdl` (one implementation on the Rust side)
- [ ] T021 [P] [US1] Implement `crates/mbr-contract-kit/src/wasm.rs` (`Tsify`/`wasm_bindgen` re-exports, `json_serializer()`), and the `example-contracts` `wasm` feature path (`cfg(target_arch = "wasm32")` `uuid/js`); `cargo check -p example-contracts --features wasm --target wasm32-unknown-unknown` passes
- [ ] T022 [US1] Implement `packages/contracts/src/canonical.ts` (`canonicalSdl(sdl): string`, `sdlHash(sdl): string` with `graphql` `parse` + hand printer + `node:crypto` SHA-256) and `packages/contracts/scripts/contract-hash.ts` writing `src/contract-hash.ts` (`export const CONTRACT_SDL_HASH = "<hex>";\n`, LF, deterministic); package script `contract-hash: node --experimental-strip-types scripts/contract-hash.ts` (Node 24 strips types natively); T015 passes
- [ ] T023 [US1] Implement `packages/contracts/codegen.ts` (`defineCodegen({ schema, documents, out })` with the FR-005 options, two `generates` entries) and default export for this repo (`schema: "./schema.graphql"`, `documents: ["../../apps/example-web/src/**/*.graphql"]`, `out: "./src/generated"`); add `@graphql-codegen/cli@^6`, `@graphql-codegen/typescript`, `@graphql-codegen/typescript-operations`, `@graphql-codegen/typed-document-node`, `graphql@^16` to the package; script `codegen: graphql-codegen --config codegen.ts`; create `apps/example-web/src/queries/me.graphql` (`query Me { me { id displayName signedInAt } }`) so codegen has one document
- [ ] T024 [US1] Create `packages/contracts/src/bridge.ts` (`export type * from "./generated-ts"; export * from "./generated-ts/constants";`) and `src/index.ts` (re-exports per data-model.md); run `make bindings`; commit `src/generated-ts/`, `src/generated/`, `src/contract-hash.ts`; T016 passes; `pnpm --filter @mbround18/contracts check lint test` green
- [ ] T025 [US1] Run `make bindings-check` and `make wasm-check` clean; T018 passes; write `crates/mbr-contract-kit/README.md` with the schema-crate manifest block (FR-001: `crate-type = ["cdylib", "rlib"]` only under `wasm`), feature table, `export_bindings.rs` snippet and the `bindings.mk` include line

**Checkpoint**: Contract bundle regenerates deterministically; stale artefacts fail `make check`.

---

## Phase 4: User Story 2 - Frontend author calls the API with one import (Priority: P1)

**Goal**: `@mbround18/api-client` with `createRequest`, `createApiClient`, `document`, `request`, errors and constants.

**Independent Test**: `pnpm --filter @mbround18/api-client test` with mocked `fetch`: POST + same-origin + marker header on every call; 401 body `{"error":"unauthenticated","loginUrl":"/auth/login"}` → `onUnauthenticated("/auth/login")` once and `AccessError{code:"unauthenticated"}`.

### Tests for User Story 2

- [ ] T026 [P] [US2] Write `packages/api-client/src/request.test.ts` (mock `fetch` via `vi.fn()`; stub `crypto.randomUUID` to a fixed value): forces `POST`, `credentials: "same-origin"`, `Content-Type`, `X-Requested-With: @mbround18/api-client`, `X-Request-Id`; `markerHeader` override; `csrfToken` adds `x-csrf-token` only when defined; an `init` with `method: "GET"` and `credentials: "include"` is overwritten; 401/403/503 dispatch exactly once each and throw `AccessError` with `status`, `body`, `requestId`; non-JSON 403 body → `{ error: "403" }`; 500 → `HttpError{bodyText}`; 2xx with mismatched `X-Contract-Hash` → `onContractMismatch(serverHash)` and the response is returned; matching hash → no event
- [ ] T027 [P] [US2] Write `packages/api-client/src/lite.test.ts`: `request(doc, vars, signal)` posts `{query, variables}`, forwards `signal`, returns typed `data`, throws `GraphQLError{errors, extensions}` on 200 with `errors`; a static test asserts `src/lite.ts` has no `urql` import (read file, regex)
- [ ] T028 [P] [US2] Write `packages/api-client/src/document.test.ts` (`document<R,V>("query Q($a: Int!) { q(a: $a) }")` yields a `TypedDocumentNode` whose `R`/`V` infer in `request` without a cast — `expectTypeOf`; invalid source throws at call time) and `packages/api-client/src/urql.test.ts` (`createApiClient` exchanges order `[cache, error, fetch]`, `preferGetMethod: false`, `url` default `/graphql`; `errorExchange` calls `onUnauthenticated` once for `extensions.code: "UNAUTHENTICATED"` and not again when `networkError` is already an `AccessError`)

### Implementation for User Story 2

- [ ] T029 [P] [US2] Implement `packages/api-client/src/constants.ts` and `src/errors.ts` per data-model.md
- [ ] T030 [US2] Implement `packages/api-client/src/request.ts` (`createRequest`) per `contracts/api-client.md`; T026 passes
- [ ] T031 [P] [US2] Implement `packages/api-client/src/document.ts` and `src/lite.ts` (`request`); T027 and the document half of T028 pass
- [ ] T032 [US2] Implement `packages/api-client/src/urql.ts` (`createApiClient`, `errorExchange` using `@urql/core` `mapExchange`, `@urql/exchange-graphcache` `cacheExchange({})`), `src/index.ts`; add `peerDependencies` `urql@^5`, `@urql/core`, `@urql/exchange-graphcache`, `graphql@^16` (+ as devDependencies); T028 passes; `check lint test` green
- [ ] T033 [US2] Write `packages/api-client/README.md` (three-line adoption: `const client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } })`, `request()` for scripts, Vitest `server.deps.inline` note from research R10)

**Checkpoint**: US1 and US2 together give a typed, hardened `/graphql` call; MVP complete.

---

## Phase 5: User Story 3 - App gates pages behind BFF sign-in without redirect loops (Priority: P2)

**Goal**: `@mbround18/auth-client` session helpers, `<AuthGate>`, `useMe`, hint, `signOut`, and the `./passkeys` subpath over 006 routes.

**Independent Test**: two `signal()` calls in one render → exactly one `location.assign`; `signInHref("/auth/login", {pathname:"/a", search:"?b=1", hash:"#c"})` → `/auth/login?return_to=%2Fa%3Fb%3D1%23c`.

### Tests for User Story 3

- [ ] T034 [P] [US3] Write `packages/auth-client/src/sign-in-href.test.ts`: the spec example; `loginUrl` with existing query appends with `&`; existing `return_to` → unchanged; off-origin `location` throws `RangeError`; encoding happens once
- [ ] T035 [P] [US3] Write `packages/auth-client/src/store.test.ts` (`signal` increments `count`, subscribers receive `loginUrl`, unsubscribe works, synchronous dispatch) and `src/urql-exchange.test.ts` (fake operation results: `extensions.code: "UNAUTHENTICATED"` → `signal("/auth/login")`; `networkError: AccessError{code:"unauthenticated", body.loginUrl:"/x"}` → `signal("/x")`; other errors → no signal; `accessEventsFor(store).onUnauthenticated` → `signal`)
- [ ] T036 [P] [US3] Write `packages/auth-client/src/auth-gate.test.tsx` (`// @vitest-environment jsdom`, `@testing-library/react`): mounted gate + two signals → `assign` called once with `signInHref` result and `fallback` rendered; `resetAuthGateForTests()` re-arms; already on login path → no assign; children render when no signal
- [ ] T037 [P] [US3] Write `packages/auth-client/src/use-me.test.tsx` (jsdom; urql `Provider` with a mocked client via `fromValue`): resolved `me` → `{ me, loading: false }` and `localStorage["mbr:signedInBefore"] === "1"`; `UNAUTHENTICATED` error → key removed; and `src/signed-in-before.test.ts` (`localStorage` throwing → `signedInBefore() === false`, setters do not throw)
- [ ] T038 [P] [US3] Write `packages/auth-client/src/passkeys.test.ts` (mock `fetch` and `vi.mock("@simplewebauthn/browser")`): `registerPasskey("laptop")` calls `POST /auth/passkeys/register/start`, passes `optionsJSON` to `startRegistration`, posts the result plus `nickname` to `/auth/passkeys/register/finish`, returns `recoveryCodes` when present; `loginWithPasskey()` uses `/auth/passkeys/login/start|finish`; `listPasskeys` GET, `renamePasskey` PATCH, `deletePasskey` DELETE, `recoverWithCode` POST `/auth/recovery`; every call carries the marker header and `credentials: "same-origin"`; a 403 `credential_cloned` surfaces as `AccessError` (`src/sign-out.test.ts`: `signOut()` POSTs `/auth/logout`)

### Implementation for User Story 3

- [ ] T039 [P] [US3] Implement `packages/auth-client/src/constants.ts`, `src/sign-in-href.ts`; T034 passes
- [ ] T040 [P] [US3] Implement `packages/auth-client/src/store.ts`, `src/urql-exchange.ts` (`urqlAuthExchange`, `accessEventsFor`); T035 passes
- [ ] T041 [US3] Implement `packages/auth-client/src/auth-gate.tsx` (module-level `redirected` flag, `useEffect` subscribe, `useSyncExternalStore` for count, `assign` prop default `window.location.assign`); T036 passes
- [ ] T042 [US3] Implement `packages/auth-client/src/signed-in-before.ts` and `src/use-me.ts` (urql `useQuery` with `MeDocument` from `@mbround18/contracts` as default; maintains the hint); T037 passes
- [ ] T043 [P] [US3] Implement `packages/auth-client/src/sign-out.ts` (`signOut` via `createRequest`) and `src/passkeys.ts` (subpath export `"./passkeys"` in `package.json`; `@simplewebauthn/browser@^13` as a regular dependency of the subpath, `react@^19`, `urql@^5` as peers); T038 passes
- [ ] T044 [US3] Write `packages/auth-client/src/index.ts`, `README.md` (states "no PKCE, no tokens in the browser; all sign-in via the 006 BFF" with a link to `specs/006-auth/spec.md`; `<AuthGate>` + `createApiClient` wiring snippet; passkeys subpath snippet); `check lint test` green

**Checkpoint**: A 401 storm in the example app yields one redirect (verified end-to-end in Phase 9).

---

## Phase 6: User Story 4 - Frontend author builds and dev-serves with the shared Vite preset (Priority: P2)

**Goal**: `@mbround18/vite-config` `vitePreset`, brotli plugin, CSP check plugin.

**Independent Test**: `pnpm --filter @mbround18/vite-config test`; later, `apps/example-web` `dist/` has `.br` siblings for every `.js`/`.css` and the manifest names `vendor-react` and `vendor-urql`.

### Tests for User Story 4

- [ ] T045 [P] [US4] Write `packages/vite-config/src/preset.test.ts`: proxy entries `/graphql` and `/auth` with `target`, `changeOrigin: true`, `ws: true`; extra `proxyPaths`; `assetsInlineLimit === 0`; `chunkSizeWarningLimit === 250`; groups `vendor-react`, `vendor-urql` present, `vendor-d3` only with `d3: true`, `extra` groups named `vendor-<name>`; `brotliPlugin` present only when `command === "build"`; `cspCheckPlugin` only with `csp.check`; `server.warmup.clientFiles`
- [ ] T046 [P] [US4] Write `packages/vite-config/src/brotli.test.ts` (temp dir with `a.js` 2 KiB, `tiny.js` 10 B, `b.css`; run plugin `closeBundle` with a fake `config.build.outDir`; `.br` exists for `a.js` and `b.css`, not `tiny.js`; originals untouched; decompresses to the same bytes) and `src/csp-check.test.ts` (fake `generateBundle` bundle with inline `<script>`, `onclick=`, `data:` href, and a clean file; `this.error` called naming the offending file and reason; clean passes)

### Implementation for User Story 4

- [ ] T047 [P] [US4] Implement `packages/vite-config/src/brotli.ts` and `src/csp-check.ts`; T046 passes
- [ ] T048 [US4] Implement `packages/vite-config/src/index.ts` (`vitePreset`, `VENDOR_GROUPS`) per `contracts/vite-config.md`; peers `vite@^8`, `@vitejs/plugin-react@^5`; T045 passes; `check lint test` green
- [ ] T049 [US4] Write `packages/vite-config/README.md`: the three-line `vite.config.ts`, `React.lazy` route convention, `--static-dir dist` serving note, how to override a field

**Checkpoint**: Preset unit-verified; build verification happens with the example app in Phase 9.

---

## Phase 7: User Story 5 - QA author gets segmentable Playwright suites from one call (Priority: P3)

**Goal**: `@mbround18/playwright-config` `defineProjects`, `definePlaywrightConfig`, `loadE2eEnv`.

**Independent Test**: `pnpm --filter @mbround18/playwright-config test`; `apps/example-web` runs `--project smoke` alone.

### Tests for User Story 5

- [ ] T050 [P] [US5] Write `packages/playwright-config/src/projects.test.ts`: `defineProjects(["auth","dashboard"])` → names, `testDir`, `grepInvert`, `serial` with `grep`, `workers: 1`, `dependencies`; `[]` → `serial` only with `dependencies: []`; `gpu: "angle"` args present, otherwise absent; multiple browsers naming
- [ ] T051 [P] [US5] Write `packages/playwright-config/src/env.test.ts` (temp `.e2e-env/` dir; `E2E_PROJECT=staging` with file → vars loaded before `baseURL`; without file → error naming the path; unset + `default.env` present → loaded; unset + absent → no-op) and `src/config.test.ts` (`webServer.command === "<cmd> --strictPort --port 4173"`, `reuseExistingServer === false`, `fullyParallel`, `forbidOnly` follows `CI`, `baseURL` from `BASE_URL` set by the env file, `globalSetup`/`globalTeardown` passthrough)

### Implementation for User Story 5

- [ ] T052 [P] [US5] Implement `packages/playwright-config/src/env.ts` (`loadE2eEnv` with `dotenv`); env half of T051 passes
- [ ] T053 [US5] Implement `packages/playwright-config/src/index.ts` (`defineProjects`, `definePlaywrightConfig`) per `contracts/playwright-config.md`; peer `@playwright/test@^1.50`, dep `dotenv@^16`; T050 and T051 pass; `check lint test` green
- [ ] T054 [US5] Write `packages/playwright-config/README.md`: `playwright.config.ts` snippet, `.e2e-env/<project>.env` convention, `--project <area>` usage, `@serial` tagging

**Checkpoint**: Config shape verified; real run happens in Phase 9.

---

## Phase 8: User Story 6 - App builds before the WASM package exists (Priority: P3)

**Goal**: `@mbround18/wasm-loader` `createLazyWasm` and `viteWasmAlias`.

**Independent Test**: `pnpm --filter @mbround18/wasm-loader test`: reject-then-resolve loader resolves on the second call; `init` invoked once across three concurrent callers.

### Tests for User Story 6

- [ ] T055 [P] [US6] Write `packages/wasm-loader/src/lazy.test.ts`: three concurrent calls → one `load()` and one `default(wasmUrl)` call, same module instance; `load()` rejects once then resolves → second call succeeds and `load` was called twice; module without `default` → no init call; `wasmUrl` forwarded
- [ ] T056 [P] [US6] Write `packages/wasm-loader/src/vite.test.ts` (temp dir; `pkgPath/package.json` absent → plugin `config()` returns alias `name → stubPath` and `console.warn` called once with both paths; present → no alias and `vite-plugin-wasm` plugin registered)

### Implementation for User Story 6

- [ ] T057 [P] [US6] Implement `packages/wasm-loader/src/lazy.ts` (`createLazyWasm`) per research R5; T055 passes
- [ ] T058 [US6] Implement `packages/wasm-loader/src/vite.ts` (`viteWasmAlias`, subpath export `"./vite"`, peer `vite@^8`, dep `vite-plugin-wasm`), `src/index.ts`; T056 passes; `check lint test` green
- [ ] T059 [US6] Write `packages/wasm-loader/README.md`: `wasm-pack build --target web --profile wasm-release` for adopters, `createLazyWasm` + `viteWasmAlias` snippet, stub file convention

**Checkpoint**: All six packages unit-tested independently.

---

## Phase 9: Example web app and Playwright feature suites (integration of US1–US6)

**Purpose**: `apps/example-web` consumes every package via `workspace:*` and proves each story end to end against the real BFF (FR-016, FR-017, SC-006). One Playwright spec per feature area.

- [ ] T060 Create `apps/example-web/package.json` (`@mbround18/example-web`, `private: true`, deps `react@^19`, `react-dom@^19`, `react-router@^7`, `urql@^5`, `graphql`, all six `@mbround18/*: workspace:*`; devDeps `vite@^8`, `@vitejs/plugin-react`, `@playwright/test`, `typescript`; scripts `dev`, `build`, `preview`, `check`, `lint`, `test` (Vitest, `passWithNoTests`), `e2e`), `tsconfig.json`, `index.html` (no inline scripts), `src/wasm-stub.ts` (typed stub exporting `validate(input: string): boolean` and `default: InitFn`)
- [ ] T061 [P] Create `apps/example-web/vite.config.ts`: `defineConfig(({ command }) => mergeConfig(vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }), { plugins: [viteWasmAlias("@mbround18/example-wasm", "packages/example-wasm/pkg", "src/wasm-stub.ts")], build: { manifest: true } }))`
- [ ] T062 [P] Create `apps/example-web/src/client.ts` (`store = createUnauthenticatedStore()`, `client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } , exchanges: [cacheExchange, urqlAuthExchange(store), errorExchange(...), fetchExchange] })`), `src/main.tsx` (urql `Provider`, `<AuthGate store fallback={<p>Redirecting to sign-in…</p>}>`, `React.lazy` routes `/` → `pages/Home`, `/wasm` → `pages/Wasm` under one `<Suspense>`), `src/pages/Home.tsx` (`useMe()` renders `displayName`; a "storm" button issues 10 concurrent `request(MeDocument)` calls for SC-006), `src/pages/Wasm.tsx` (`createLazyWasm(() => import("@mbround18/example-wasm"))` and renders `validate("x")` result)
- [ ] T063 Create `apps/example-web/playwright.config.ts` (`definePlaywrightConfig({ featureAreas: ["smoke", "auth", "api", "wasm"], port: Number(process.env.PORT ?? 8080), command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist" })`) and `.e2e-env/default.env` (`BASE_URL=http://localhost:8080`, `PORT=8080`); confirm `apps/example-service` honours `--static-dir` with SPA fallback (005) and runs with the in-memory auth store and fake IdP from 006 for e2e
- [ ] T064 [P] [US4] Write `apps/example-web/tests/e2e/smoke/render.spec.ts`: page loads at `/`, `<title>` present, no console errors, response for `/assets/*.js` has a `.br` sibling (`HEAD` request) and `dist/.vite/manifest.json` contains `vendor-react` and `vendor-urql` (read from disk in the test)
- [ ] T065 [P] [US3] Write `apps/example-web/tests/e2e/auth/redirect.spec.ts`: anonymous visit to `/?x=1#y` → navigation ends at `/auth/login?return_to=%2F%3Fx%3D1%23y` (fake IdP page from 006 testkit) ; after completing the fake IdP flow the browser returns to `/?x=1#y` and `localStorage["mbr:signedInBefore"] === "1"`; the "storm" button on a session that was revoked server-side produces exactly one navigation to `/auth/login` (count `framenavigated` events) — SC-006
- [ ] T066 [P] [US2] Write `apps/example-web/tests/e2e/api/query.spec.ts`: signed-in session; Home renders `displayName` from `/graphql`; the request was `POST` with `X-Requested-With: @mbround18/api-client` and `credentials` cookies (intercept with `page.route`); response carried `X-Contract-Hash` equal to `CONTRACT_SDL_HASH` imported from `@mbround18/contracts`
- [ ] T067 [P] [US6] Write `apps/example-web/tests/e2e/wasm/lazy.spec.ts`: navigate to `/wasm`; the lazy route chunk loads; the stub result renders; no request for a `.wasm` file was made (stub path)
- [ ] T068 Run `pnpm --filter @mbround18/example-web build` (CSP check passes, `.br` files emitted), then `pnpm e2e` locally; all four projects green; `pnpm e2e --project smoke` runs alone; record timings against SC-002
- [ ] T069 Write `apps/example-web/llms.md` (worked wiring reference) and a short `apps/example-web/README.md`

**Checkpoint**: Every story verified end to end against the real BFF; CI `e2e` job green.

---

## Phase 10: Polish & Cross-Cutting Concerns

- [ ] T070 [P] Write `packages/contracts/llms.md`, `packages/wasm-loader/llms.md`, `packages/api-client/llms.md`, `packages/auth-client/llms.md`, `packages/vite-config/llms.md`, `packages/playwright-config/llms.md`, `crates/mbr-contract-kit/llms.md` with the six 001 sections (Purpose, When not to use, Features, Environment, Wiring example, Test adapter — for TS packages "Test adapter" names the mocked `fetch`/`localStorage`/store helpers the package exports for tests)
- [ ] T071 Run `make llms`; commit `llms.txt` / `llms-full.txt`; `make llms-check` green; verify every package and the kit appear in the index
- [ ] T072 [P] Write `docs/guides/adopting-ts-packages.md` (git-dep pin, `server.deps.inline` for Vitest, `vite.config.ts`/`playwright.config.ts` three-liners) and `docs/guides/migration-nats-map-web.md` (SC-001 dry-run: files nats-map deletes — `export_bindings` test, `wasm` loader, `api.ts`, `AuthGate`, `vite.config.ts` chunks, `playwright.config.ts` — and the `workspace:*`/git lines it adds)
- [ ] T073 [P] Add `CHANGELOG.md` entries under Unreleased for `mbr-contract-kit` and the six packages; update `README.md` (root) with the `packages/*` list and `CONTRIBUTING.md` (package checklist: skeleton shape, `llms.md`, tests before code, no `any`, exported constants, `bindings-check`)
- [ ] T074 Security hardening pass: grep `packages/` for `credentials: "include"`, `dangerouslySetInnerHTML`, `eval`, `localStorage` writes outside `signed-in-before.ts`, and `any`; confirm `cspCheckPlugin` is on in example-web; confirm `.e2e-env/*.env` contains no secrets and is gitignored except `default.env`
- [ ] T075 Run `make check` (now including `bindings-check`, `wasm-check`), `make web-check`, `make e2e`; run `quickstart.md` top to bottom on a clean clone; confirm CI green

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
