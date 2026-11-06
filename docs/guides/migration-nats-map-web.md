# Migrating nats-map's web app to the TypeScript packages

This is the dry run for success criterion SC-001 of
[spec 012](../../specs/012-ts-packages/spec.md): could `../nats-map` adopt the
[`@mbround18/*` packages](adopting-ts-packages.md) with a change that only removes code? The
answer comes from reading nats-map at `a360404` with its working tree as found (including an
uncommitted `apps/web/vite.config.ts`). No change was applied, so line figures for edited files
are estimates. Deleted-file figures are exact `wc -l` counts.

**Verdict: partially met.** Three files go away and six shrink, but the migration also has to
add dependency lines, a small Rust test, pnpm overrides and a `contract-hash` script, and five
pieces of nats-map have no package equivalent yet (see [Gaps](#gaps)).

## Files

| File | Lines | Outcome |
|---|---:|---|
| `crates/natsmap-schema/tests/ts_export.rs` | 41 | Deleted. A new `export_bindings.rs` (about 18 lines) calls `mbr_contract_kit::export_ts` |
| `apps/web/src/auth/AuthGate.tsx` | 49 | Deleted. `<AuthGate store fallback>` from `@mbround18/auth-client` |
| `apps/web/src/auth/__tests__/AuthGate.test.tsx` | 146 | Deleted with it; the package carries the tests |
| `apps/web/src/graphql/identity.ts` | 88 | Shrinks by about 45: `signInHref`, the `unauthenticated` store, `useUnauthenticatedCount`, `isUnauthenticated` and `UNAUTHENTICATED` go. `AuthMode`, `parseAuthMode`, `canFetcher` and `toDecision` stay |
| `apps/web/src/graphql/__tests__/identity.test.ts` | 91 | Shrinks with it: the tests of the removed helpers go |
| `apps/web/src/graphql/client.ts` | 84 | Shrinks to `createApiClient({ events: accessEventsFor(store), exchanges: [cacheExchange, urqlAuthExchange(store), fetchExchange, subscriptionExchange(...)] })`. The `graphql-ws` subscription setup stays |
| `packages/map-wasm/src/loader.ts` | 98 | `loadModule()` (about 15 lines of `modulePromise ??=` and reset-on-failure) becomes `createLazyWasm(() => import("natsmap-map-render"))`. The `Renderer`, event sink and guard stay |
| `apps/web/vite.config.ts` | 69 | Shrinks to about 15 lines with `vitePreset({ apiOrigin, command, warmup: ["./src/routes/*.tsx"], codeSplitting: { d3: true, extra } })` and `...viteWasmAlias("natsmap-map-render", ...)`. The `vite-plugin-compression2` dependency goes |
| `tests/e2e/playwright.config.ts` | 124 | Only the env loader and project generation are replaced. Launch args, the auth project's overrides and the web server's env stay |
| `packages/schema/src/index.ts` | 114 | Small import edit if the generated file is renamed |
| `packages/map-wasm/src/renderer-missing.ts` | 21 | Kept as `viteWasmAlias`'s stub |
| `packages/schema/codegen.ts` | 45 | Kept (custom scalars, see Gaps) |
| `apps/web/src/auth/useMe.tsx` | 35 | Kept. It carries app state (`mode`, `loginUrl`, `logoutUrl`) for `AccountMenu` and `AppShell`. Its query can move to `useMe(MeDocument)` and its unauthenticated check simplifies |

Removed: 236 lines in three files, plus roughly 200 more across the six files that shrink. Added:
about 18 lines of Rust, plus the configuration below.

## Lines the migration adds

- `apps/web/package.json`: `@mbround18/{api-client,auth-client,contracts,vite-config,wasm-loader}`,
  the `@urql/core`, `@urql/exchange-graphcache` and `wonka` peers, and
  `"natsmap-map-render": "link:../../packages/map-wasm/pkg"`, so the import resolves when the
  wasm-pack output exists. How pnpm handles a `link:` to a missing directory was not tested.
- `packages/map-wasm/package.json`: `@mbround18/wasm-loader`.
- `tests/e2e/package.json`: `@mbround18/playwright-config`.
- `pnpm-workspace.yaml`: `blockExoticSubdeps: false` and `overrides` for `@mbround18/contracts`
  and `@mbround18/api-client` (see [Install](adopting-ts-packages.md#install)).
- `crates/natsmap-schema/Cargo.toml`: the `mbr-contract-kit` git dependency,
  `ts = ["mbr-contract-kit/ts", "dep:ts-rs"]` and a `[[test]] export_bindings` entry.
- Version bumps to meet the peers: `vite` 8.3.4 to ^8.3.6, `@playwright/test` 1.64 to ^1.65,
  `@vitejs/plugin-react` 6.1.2 to ^6.2.1, `graphql` 17.0.2 to ^17.1, `react` 19.3.0 to ^19.3.1.
  TypeScript 5.9.3 is fine.

## Gaps

These keep SC-001 from being "only removes code". Each one is a candidate follow-up in the
packages, not a nats-map change.

1. **Subscriptions.** `@mbround18/api-client` has no WebSocket transport. nats-map keeps its
   `graphql-ws` client and passes `subscriptionExchange` through `exchanges`.
2. **Custom scalars.** nats-map's schema has `Timestamp`, `Duration`, `JSON` and `Bytes`.
   `defineCodegen` has a fixed scalar map with `strictScalars` and no `scalars` option, so
   `codegen.ts` stays as it is.
3. **`contract-hash` script.** `make bindings` runs the contracts package's `contract-hash`
   script. nats-map's `packages/schema` has none, so it has to add one before it can include
   `bindings.mk`.
4. **Playwright web server.** `definePlaywrightConfig` has no `webServer.env` option and fixed
   `retries`. nats-map sets `NATSMAP_SERVER_URL` for its Vite server, runs it from
   `../../apps/web` with `--strictPort`, adds Vulkan GPU arguments and uses `retries: 2`. It would
   keep a post-processing step on the returned config, or use only `defineProjects`.
5. **pnpm git dependencies.** The `workspace:*` links between packages need the overrides above
   in every consumer.

## Behaviour that carries over

- nats-map mounts its login at same-origin `/auth/login`, which is `urqlAuthExchange`'s
  default fallback. `signInHref` rejects a login URL on another origin, and nats-map has none.
- nats-map's server sends the error code `UNAUTHENTICATED` in upper case, which the exchange
  accepts.
- In nats-map's `implicit` auth mode the server never reports an unauthenticated request, so
  `AuthGate` never redirects, the same as nats-map's current gate.
