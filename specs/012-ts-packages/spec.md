# Feature Specification: TypeScript Packages and Contract Kit

**Feature Branch**: `012-ts-packages`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "Rust→TS contract kit (ts-rs/tsify/wasm feature convention, export_ts, SDL contract gates), and the `@mbround18/*` pnpm packages: contracts, wasm-loader, api-client, auth-client, vite-config, playwright-config, plus an example web app"

**Research**: `docs/research/05-mcp-ts-contracts-patterns.md` Part B (§B1–B4, "Recommended" items 1, 3–7)

**Depends on**: 001 (pnpm workspace, `tsconfig.base.json`, `web-check`), 006-auth (BFF cookie model, `/auth/login?return_to=`, 401 body `{"error":"unauthenticated","loginUrl"}`), 010-graphql-flags (`export-schema`, SDL contract check, `CONTRACT_SDL_HASH`)

## Context

Six sibling frontends (fathom, nats-map, finops, keycloak, viki, bopomofo, valheim) each carry a hand-rolled copy of the same browser plumbing. The ts-rs export configuration (`with_large_int("number")`, clean out-dir, barrel, `constants.ts`) is written three times; the lazy memoised WASM loader is written three times, and only the keycloak copy resets on failure; a POST-only same-origin urql/fetch client against `/graphql` exists in four repos; the `/graphql` dev proxy, vendor chunk groups and brotli build step are repeated in every Vite config; nats-map's Playwright config (project per feature area, `@serial` project, `E2E_PROJECT` env loading, strict-port webServer) is the shape the others are converging on by copy-paste. On the Rust side, the dual-target schema crate (serde-only default, `graphql`/`ts`/`wasm` features, wasm32 `uuid/js`) is reinvented in nats-map, finops and valheim, and only bopomofo gates it with a wasm32 build check. This feature lifts each pattern once into `crates/mbr-contract-kit` and `packages/*`, and proves them with `apps/example-web`, the thin reference frontend for `apps/example-service`.

`packages/ui` (shared components, theme, brand) is explicitly out of scope: a design system is a separate decision and no two sibling repos agree on one today.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Backend author publishes typed contracts to the frontend (Priority: P1)

A service author adds `mbr-contract-kit` to their schema crate, enables the `ts` feature, and runs one test. Rust types annotated with `#[derive(TS)]` land in `packages/contracts/src/bridge.ts` as a single file with a barrel and constants; the GraphQL SDL is exported and hashed; CI fails if any generated file is stale or if the server's SDL drifts from the committed one.

**Why this priority**: Contracts are the dependency of every other package here and the reason the TS side exists. Without them, `api-client` and `auth-client` have nothing typed to call.

**Independent Test**: Delete `packages/contracts/src/bridge.ts`, `schema.graphql` and `generated/`; `make bindings` regenerates them byte-identically; `make bindings-check` fails when any is edited by hand.

**Acceptance Scenarios**:

1. **Given** a crate with `mbr-contract-kit` and types deriving `TS`, **When** `cargo test --features ts` runs, **Then** `export_ts` clears the out dir, writes one `.ts` per type, `index.ts` re-exporting them with `export type *`, and `constants.ts`, and no exported type contains `bigint`.
2. **Given** a required type name listed in the export config is missing from the output, **When** the export test runs, **Then** it fails naming the missing type.
3. **Given** the server's SDL has changed, **When** `cargo test` runs without `CONTRACT_BLESS=1`, **Then** `assert_sdl_matches` fails with a normalised diff; **When** run with `CONTRACT_BLESS=1`, **Then** `schema.graphql` is rewritten and the test passes.
4. **Given** a schema crate with the `wasm` feature, **When** `make wasm-check` runs, **Then** it builds for `wasm32-unknown-unknown` with default features and fails if any non-wasm32-clean dependency is reachable.
5. **Given** `schema.graphql` changed, **When** `pnpm --filter @mbround18/contracts codegen` runs, **Then** `generated/schema.ts` and `generated/graphql.ts` are regenerated and `contract-hash` writes a new `CONTRACT_SDL_HASH`.

---

### User Story 2 - Frontend author calls the API with one import (Priority: P1)

A frontend author adds `@mbround18/api-client` and `@mbround18/contracts`, calls `createApiClient()`, and gets a POST-only, same-origin, credentialed urql client whose 401/403/503 problem responses are dispatched to callbacks rather than surfacing as generic network errors. A script or test that does not want urql uses `request(doc, vars, signal)` with the same transport.

**Why this priority**: The client is written in four repos today with different error handling; a 401 that is not recognised as "unauthenticated" is the most common cause of a broken login loop.

**Independent Test**: Vitest with a mocked `fetch`: `createRequest` sends `credentials: "same-origin"`, the marker header, and `POST`; a 401 body `{"error":"unauthenticated","loginUrl":"/auth/login"}` triggers `events.onUnauthenticated("/auth/login")` exactly once.

**Acceptance Scenarios**:

1. **Given** `createRequest(events, fetch)`, **When** any request is made, **Then** it uses `POST`, `credentials: "same-origin"`, `Content-Type: application/json`, and header `X-Requested-With: @mbround18/api-client` (overridable via `markerHeader`).
2. **Given** a 401 whose body matches the 006 shape, **When** the response is read, **Then** `events.onUnauthenticated(loginUrl)` is called and the error is rethrown as `AccessError` with `code: "unauthenticated"`.
3. **Given** a 403 or 503 problem body, **When** read, **Then** `onForbidden` or `onUnavailable` is called respectively; any other non-2xx surfaces as `HttpError` with status and body text.
4. **Given** `request(doc, vars, signal)` and a 200 response carrying `errors`, **When** awaited, **Then** it throws `GraphQLError` containing the server's `errors` array and `extensions`.
5. **Given** `document<R, V>()` wrapping a string, **When** passed to `request` or urql, **Then** `R` and `V` are inferred without a cast.

---

### User Story 3 - App gates pages behind BFF sign-in without redirect loops (Priority: P2)

A frontend author wraps routes in `<AuthGate>`. On a 401 from the API, the gate redirects to `signInHref(loginUrl, location)` once per page load and never again until the page reloads; after sign-in the BFF returns to the exact `return_to`. `useMe()` exposes the current user from `/me` (or the configured query) and the `signedInBefore` hint lets the app skip the anonymous landing for returning users.

**Why this priority**: Depends on US2's event dispatch. Encodes the one tricky behaviour (one redirect per load, signal outside React) that nats-map and bopomofo both got wrong once.

**Independent Test**: Vitest with React Testing Library: two 401s in one render cycle produce exactly one `location.assign`; `signInHref("/auth/login", {pathname:"/a", search:"?b=1", hash:"#c"})` equals `/auth/login?return_to=%2Fa%3Fb%3D1%23c`.

**Acceptance Scenarios**:

1. **Given** an unauthenticated store and the urql error exchange, **When** any operation errors with code `unauthenticated`, **Then** the store's `signal(loginUrl)` is called outside React and the gate's subscriber fires.
2. **Given** `<AuthGate>` mounted, **When** the signal fires twice, **Then** `window.location.assign` is called once with the `signInHref` result.
3. **Given** `signInHref(loginUrl, location)`, **When** `loginUrl` already has a query string, **Then** `return_to` is appended with `&` and encoded once.
4. **Given** a successful `useMe()` result, **When** it resolves, **Then** `localStorage["mbr:signedInBefore"]` is set to `"1"`, and `signedInBefore()` returns `true` on the next load; a 401 clears it.

---

### User Story 4 - Frontend author builds and dev-serves with the shared Vite preset (Priority: P2)

A frontend author's `vite.config.ts` is three lines: import the preset, pass the backend origin and optional chunk groups, export. They get the `/graphql` proxy with WebSocket upgrade, vendor chunk groups, `server.warmup`, brotli precompression on `vite build` only, and an optional CSP check that fails the build if an inline script or data: URL would be emitted.

**Why this priority**: Pure drift removal; medium value, low complexity; depends on 001's pnpm workspace only.

**Independent Test**: `apps/example-web` builds with the preset; the output contains `.br` siblings for every `.js`/`.css`, no asset is inlined, and the chunk manifest contains `vendor-react` and `vendor-urql`.

**Acceptance Scenarios**:

1. **Given** `vitePreset({ apiOrigin: "http://localhost:8080" })`, **When** `vite dev` runs, **Then** `/graphql` is proxied to that origin with `ws: true` and `changeOrigin: true`.
2. **Given** the default preset, **When** `vite build` runs, **Then** `assetsInlineLimit` is `0`, `chunkSizeWarningLimit` is `250`, and vendor groups `react` and `urql` exist; `d3` appears only when `codeSplitting.d3: true`.
3. **Given** `csp: { check: true }`, **When** the build emits HTML with an inline `<script>`, **Then** the build fails naming the file.

---

### User Story 5 - QA author gets segmentable Playwright suites from one call (Priority: P3)

A test author calls `defineProjects(["auth", "dashboard"])` and gets one Playwright project per feature area filtered by directory, a `serial` project for `@serial`-tagged tests with `workers: 1` that depends on the feature projects, an env file loaded from `.e2e-env/<E2E_PROJECT>.env`, and a `webServer` that starts the app on a strict port and never reuses an existing server.

**Why this priority**: Required by the global rule that E2E suites are segmentable per feature; valuable but the last thing an adopter needs.

**Independent Test**: `pnpm --filter @mbround18/playwright-config test` asserts the generated config shape; `apps/example-web` runs the `smoke` project alone with `--project smoke`.

**Acceptance Scenarios**:

1. **Given** `defineProjects(["auth","dashboard"])`, **When** inspected, **Then** projects `auth` (`testDir: tests/e2e/auth`), `dashboard`, and `serial` (`grep: /@serial/`, `workers: 1`, `dependencies: ["auth","dashboard"]`) exist and the feature projects carry `grepInvert: /@serial/`.
2. **Given** `E2E_PROJECT=staging` and `.e2e-env/staging.env`, **When** the config loads, **Then** its variables are available to `process.env` before `baseURL` is computed; a missing file is a config-time error naming the path.
3. **Given** a server already listening on the configured port, **When** Playwright starts, **Then** it fails fast (`reuseExistingServer: false`, `--strictPort`) instead of silently testing the wrong build.
4. **Given** `gpu: "angle"`, **When** the Chromium project launches, **Then** `--use-angle=swiftshader` and `--enable-unsafe-swiftshader` are passed; otherwise no GPU flags are present.

---

### User Story 6 - App builds before the WASM package exists (Priority: P3)

A frontend author imports a WASM-backed validator through `createLazyWasm`. The module initialises once on first use, a failed load is retried on the next call rather than caching the rejection, and `viteWasmAlias` substitutes a typed stub so `vite build` succeeds on a machine without `wasm-pack` output.

**Why this priority**: Only the repos with browser-executed types need it; independent of everything but the contracts package layout.

**Independent Test**: Vitest: a loader whose `import()` rejects once and resolves the second time resolves on the second call; `init` is invoked exactly once across concurrent callers.

**Acceptance Scenarios**:

1. **Given** `createLazyWasm(() => import("@mbround18/example-wasm"), wasmUrl)`, **When** called concurrently three times, **Then** `import()` and `init()` each run once and all callers receive the same module.
2. **Given** the first load rejects, **When** called again, **Then** the memoised promise has been reset and the import is attempted again.
3. **Given** `viteWasmAlias("@mbround18/example-wasm", "packages/example-wasm/pkg", "src/wasm-stub.ts")` and no `pkg/` directory, **When** `vite build` runs, **Then** the alias resolves to the stub and a one-line warning is printed; with `pkg/` present the real package is used.

---

### Edge Cases

- ts-rs emits `bigint` for `u64`/`i64` when `with_large_int` is not set: `export_ts` always sets `"number"` and the post-export assertion fails on any `bigint` token so the regression cannot ship silently.
- Two Rust types export to the same TS file name: `export_ts` fails with both Rust paths rather than letting the second overwrite the first.
- SDL comparison must ignore type ordering, descriptions and directive order; `assert_sdl_matches` normalises both sides with `async_graphql_parser` before comparing.
- `CONTRACT_SDL_HASH` on the client and server differ at runtime: the client treats the server's `/graphql` `X-Contract-Hash` response header mismatch as `events.onContractMismatch(serverHash)` and does not redirect to login.
- `AuthGate` while already on the login URL or `return_to` points off-origin: `signInHref` only accepts same-origin `location` and never nests a `return_to` inside an existing one.
- `localStorage` unavailable (private mode, SSR): `signedInBefore` returns `false` and setters are no-ops; nothing throws.
- Brotli precompression in `vite dev`: disabled; only `vite build` emits `.br`, so dev HMR is unaffected.
- `E2E_PROJECT` unset: no env file is loaded and `.e2e-env/default.env` is used if present; no error.
- `@serial` test exists but no feature project is given: `serial` has empty `dependencies` and still runs with `workers: 1`.
- A `wasm` feature crate compiles natively but pulls `getrandom` without `js` on wasm32: `wasm-check` catches it; `mbr-contract-kit`'s `wasm` feature enables `uuid/js` and `getrandom/wasm_js` for the target.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `crates/mbr-contract-kit` MUST define the feature convention: default = serde-only, wasm32-clean; `graphql` enables `async-graphql` derives and re-exports `assert_sdl_matches(expected_path, actual_sdl)` and `bless_or_assert(path, actual, env_var)` from 010; `ts` enables `ts-rs` and `export_ts`; `wasm` enables `tsify` + `wasm-bindgen` and, on `wasm32`, `uuid/js`. A consuming crate MUST declare `crate-type = ["cdylib", "rlib"]` only when it enables `wasm`; the kit's README MUST show the manifest block.
- **FR-002**: `export_ts(out_dir: &Path, cfg: ExportConfig) -> Result<Report>` MUST: remove `*.ts` in `out_dir` first; apply `ts_rs::Config::new().with_large_int("number")`; write `index.ts` with `export type * from "./<file>"` per type in sorted order; write `constants.ts` from `cfg.constants: Vec<(name, serde_json::Value)>`; fail if any `cfg.required: &[&str]` name is absent, if any output contains the token `bigint`, or if two types map to one file. `Report` lists files written.
- **FR-003**: The kit MUST ship `mk/bindings.mk` with targets `bindings` (runs the export tests with `--features ts`, then `pnpm codegen` in the contracts package) and `bindings-check` (`bindings` followed by `git status --porcelain -- <paths>` must be empty), and `wasm-check` (`cargo check --target wasm32-unknown-unknown --no-default-features` for each crate listed in `WASM_CRATES`). The root `Makefile` `check` target MUST include `bindings-check` and `wasm-check`; CI MUST run both.
- **FR-004**: `packages/contracts` (`@mbround18/contracts`) MUST hold `schema.graphql` at its root (the `export-schema` target of 010 writes there), `src/bridge.ts` + `src/generated-ts/` from `export_ts`, `src/generated/schema.ts` and `src/generated/graphql.ts` from graphql-codegen, and export `CONTRACT_SDL_HASH` from `src/contract-hash.ts`.
- **FR-005**: The codegen config MUST produce two outputs: `schema.ts` via the `typescript` plugin, and `graphql.ts` via `typescript-operations` + `typed-document-node` with `importSchemaTypesFrom: "./schema"`; shared options `strictScalars: true`, `scalars: { DateTime: "string", UUID: "string", JSON: "unknown", BigInt: "number" }`, `enumsAsTypes: true`, `useTypeImports: true`, `skipTypename: true`, `avoidOptionals: { field: true }`. Operations are read from `src/**/*.graphql` of the consuming app via a `documents` override.
- **FR-006**: The `contract-hash` script MUST compute SHA-256 of the normalised SDL (same normalisation as 010), write `export const CONTRACT_SDL_HASH = "<hex>"`, and be deterministic across platforms (LF normalised). The Rust server from 010 MUST expose the same hash on `/graphql` responses as `X-Contract-Hash` so `api-client` can detect a mismatched server.
- **FR-007**: `packages/wasm-loader` (`@mbround18/wasm-loader`) MUST export `createLazyWasm<M>(load: () => Promise<M & { default?: InitFn }>, wasmUrl?: string | URL): () => Promise<M>` that memoises the in-flight promise (`loading ??= load().then(init)`), resets it to `undefined` on rejection, and calls `init(wasmUrl)` once; and `viteWasmAlias(name, pkgPath, stubPath): Plugin` that aliases `name` to `stubPath` when `pkgPath/package.json` is absent, printing one warning, and registers `vite-plugin-wasm` otherwise.
- **FR-008**: `packages/api-client` (`@mbround18/api-client`) MUST export `createRequest(events: AccessEvents, fetchImpl = globalThis.fetch, opts?)` returning a `fetch`-compatible function that forces `POST`, `credentials: "same-origin"`, JSON content type and a marker header, reads problem bodies on 401/403/503 and dispatches to `events.onUnauthenticated(loginUrl)`, `onForbidden(body)`, `onUnavailable(body)`, compares `X-Contract-Hash` against `CONTRACT_SDL_HASH` when `opts.contractHash` is set and calls `onContractMismatch`, then rethrows `AccessError`/`HttpError`.
- **FR-009**: `createApiClient({ url = "/graphql", events, exchanges? })` MUST return an urql `Client` with exchanges `[cacheExchange, errorExchange(events), fetchExchange]`, `preferGetMethod: false`, and `fetch` from `createRequest`; `document<R, V>(source: string): TypedDocumentNode<R, V>` and `request<R, V>(doc, vars, signal?)` MUST be exported, the latter throwing `GraphQLError { errors, extensions }` on a 200 with `errors` and never importing urql.
- **FR-010**: `packages/auth-client` (`@mbround18/auth-client`) MUST export `signInHref(loginUrl, location)` (same-origin `location` only; `return_to = pathname + search + hash`, URL-encoded once, appended with `?` or `&`), `createUnauthenticatedStore()` (`signal(loginUrl)`, `subscribe(cb)`, `count`), `urqlAuthExchange(store)` that signals on `extensions.code === "UNAUTHENTICATED"` or `AccessError.code === "unauthenticated"`, `<AuthGate store fallback>` that calls `location.assign(signInHref(...))` at most once per page load, `useMe<T>(query)` returning `{ me, loading, error }` and maintaining the hint, and `signedInBefore()` / `clearSignedInBefore()` over `localStorage["mbr:signedInBefore"]`.
- **FR-011**: `auth-client` MUST NOT implement PKCE, token storage or refresh in the browser; all sign-in goes through the 006 BFF endpoints. The README MUST state this and link to 006.
- **FR-012**: `packages/vite-config` (`@mbround18/vite-config`) MUST export `vitePreset(opts: { apiOrigin: string; proxyPaths?: string[]; codeSplitting?: { d3?: boolean; extra?: Record<string, string[]> }; csp?: { check?: boolean }; warmup?: string[] }): UserConfig` producing React plugin, `server.proxy` for `/graphql` (+ `proxyPaths`, default also `/auth`) with `ws: true`, `server.warmup.clientFiles`, `build.assetsInlineLimit: 0`, `build.chunkSizeWarningLimit: 250`, Rolldown `codeSplitting.groups` `react` (`react`, `react-dom`, `react-router`) and `urql` (`urql`, `@urql/*`, `graphql`), `d3` when enabled, brotli precompression plugin applied only when `command === "build"`, and the CSP check plugin when `csp.check` is set.
- **FR-013**: `packages/playwright-config` (`@mbround18/playwright-config`) MUST export `defineProjects(featureAreas: string[], opts?: { testRoot?: string; browsers?; gpu?: "none" | "angle" })` returning `projects` as in US5, and `definePlaywrightConfig(opts: { featureAreas; port: number; command: string; baseURL?; globalSetup?; globalTeardown? })` that loads `.e2e-env/${E2E_PROJECT ?? "default"}.env` via `dotenv` when the file exists (error only when `E2E_PROJECT` is explicitly set and the file is missing), sets `webServer: { command: "<command> --strictPort --port <port>", port, reuseExistingServer: false }`, `fullyParallel: true`, `forbidOnly: !!process.env.CI`, and wires the global hooks.
- **FR-014**: Every package MUST be ESM (`"type": "module"`), expose `"exports": { ".": "./src/index.ts" }` with `"types"` pointing at the same source, have no build step, declare `react`/`urql`/`vite`/`@playwright/test` as `peerDependencies` where used, extend `tsconfig.base.json`, and provide `check` (tsc `--noEmit`), `lint` and `test` (Vitest) scripts invoked by the root `pnpm -r check`.
- **FR-015**: Each package MUST ship Vitest unit tests covering its acceptance scenarios above with mocked `fetch`/`localStorage`/`location` and no network; tests MUST be deterministic (no timers without fake clocks).
- **FR-016**: `apps/example-web` MUST be a Vite + React 19 app consuming every package via `workspace:*`: `vite.config.ts` uses `vitePreset`, `main.tsx` wraps routes in `<AuthGate>`, one page queries `apps/example-service` through `createApiClient` using a typed document from `@mbround18/contracts`, one route lazily loads a WASM stub via `createLazyWasm`, and `playwright.config.ts` is `definePlaywrightConfig({ featureAreas: ["smoke"], ... })` with a single smoke test asserting the page renders and the unauthenticated redirect lands on `/auth/login?return_to=`.
- **FR-017**: `apps/example-service` (from 005/006/010) MUST serve `apps/example-web/dist` via `--static-dir`, so the Playwright smoke project runs against the real BFF; the e2e env file `.e2e-env/default.env` MUST set `BASE_URL` and `PORT`.
- **FR-018**: Every package MUST carry an `llms.md` fragment with the six sections of 001 FR-010 and a `README.md` with a copy-pasteable adoption snippet; the 001 `llms` generator MUST include `packages/*`.
- **FR-019**: `pnpm-workspace.yaml` MUST add `apps/*`; root scripts MUST gain `codegen` (contracts) and `e2e` (example-web smoke); CI `web-check` MUST run `pnpm -r check && pnpm -r test` and a separate `e2e` job MUST run the smoke project against the built example service.
- **FR-020**: Marker header name and value, localStorage key, and `UNAUTHENTICATED` code string MUST be exported constants so an adopter can read them in server config or tests rather than retyping them.

### Key Entities

- **Contract bundle**: the set of generated artefacts for one service: `schema.graphql`, `generated/schema.ts`, `generated/graphql.ts`, `bridge.ts`, `constants.ts`, `CONTRACT_SDL_HASH`; regenerated together by `make bindings`, checked by `bindings-check`.
- **Export config**: `ExportConfig { required: &[&str], constants: Vec<(String, Value)> }`, the only per-crate input to `export_ts`.
- **AccessEvents**: `{ onUnauthenticated(loginUrl), onForbidden(body), onUnavailable(body), onContractMismatch(serverHash) }`; the contract between `api-client` and `auth-client`.
- **Unauthenticated store**: a framework-free signal with `signal`, `subscribe`, `count`; the only shared state between the urql exchange and `<AuthGate>`.
- **Feature area**: a directory under the test root that becomes one Playwright project; the unit of E2E segmentation.
- **Preset**: a function returning a tool config (`vitePreset`, `definePlaywrightConfig`) that an app spreads and may override field-by-field.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: nats-map, finops and bopomofo can each delete their local ts-rs export test, WASM loader, API client, auth gate, Vite config and Playwright config in favour of these packages with a diff that only removes code plus `workspace:*`/git dependency lines; validated by a dry-run migration note for at least one of them in `docs/guides/`.
- **SC-002**: `pnpm -r check && pnpm -r test` for all `packages/*` completes in under 60 seconds on a warm cache; the example-web smoke project under 2 minutes including server start.
- **SC-003**: A deliberately stale `bridge.ts`, `schema.graphql` or `CONTRACT_SDL_HASH` fails `make check` and CI on the first run, every time.
- **SC-004**: Zero `bigint` tokens and zero `any` in generated contract output; `strictScalars` leaves no unmapped scalar.
- **SC-005**: An adopter reaches a working, authenticated `/graphql` call in a new Vite app in under 15 minutes using only `llms-full.txt` and the package READMEs.
- **SC-006**: A single 401 storm (10 concurrent failing operations) produces exactly one login redirect in `apps/example-web`, verified by the smoke test.

## Assumptions

- The BFF contract is exactly as 006 specifies: cookie session, `GET /auth/login?return_to=<encoded path>`, 401 JSON body `{"error":"unauthenticated","loginUrl":"..."}`; no bearer tokens reach the browser.
- The GraphQL server is 010's `async-graphql` stack with its normalised-SDL comparison and `export-schema` subcommand; this feature consumes those, it does not redefine them.
- Vite 8 (Rolldown) is the baseline, so `build.rolldownOptions.codeSplitting.groups` is used rather than `manualChunks`; React 19, urql 5, Playwright current stable, graphql-codegen current stable.
- `packages/ui` and any theme/brand package are deferred to a future spec; `apps/example-web` uses unstyled markup.
- WASM output (`wasm-pack --target web --profile wasm-release`) lives in a per-service `packages/<name>-wasm/pkg` in the consuming repo; this repo ships only a stub-backed example to exercise the loader and alias.
- `apps/example-web` is a reference, not a product; it has no routing beyond two pages and no state management library.
