# Adopting the TypeScript packages

Six `@mbround18/*` packages replace the browser plumbing each frontend used to copy: the
contract types, the GraphQL client, the auth gate, the Vite and Playwright configs and the lazy
WASM loader ([spec 012](../../specs/012-ts-packages/spec.md)). They ship TypeScript source with
no build step and are not published to npm. Each package's `llms.md` is the full API reference,
and [`llms-full.txt`](../../llms-full.txt) carries all of them.

| Package | Replaces | Reference |
|---|---|---|
| `@mbround18/contracts` | hand-run ts-rs exports, codegen config, the contract hash | [`llms.md`](../../packages/contracts/llms.md) |
| `@mbround18/api-client` | `api.ts` / `client.ts`: the urql client and fetch wrapper | [`llms.md`](../../packages/api-client/llms.md) |
| `@mbround18/auth-client` | `AuthGate`, `useMe`, sign-in redirects, passkey calls | [`llms.md`](../../packages/auth-client/llms.md) |
| `@mbround18/vite-config` | `vite.config.ts` proxy, vendor chunks, Brotli, CSP check | [`llms.md`](../../packages/vite-config/llms.md) |
| `@mbround18/playwright-config` | `playwright.config.ts` projects, env files, web server | [`llms.md`](../../packages/playwright-config/llms.md) |
| `@mbround18/wasm-loader` | the memoised `import()` + `init` loader and the "no WASM yet" alias | [`llms.md`](../../packages/wasm-loader/llms.md) |
| `@mbround18/offline` | hand-rolled retry queues, service-worker registration, upload chunking | [`llms.md`](../../packages/offline/llms.md), [offline guide](offline.md) |
| `@mbround18/release-signing` | the signature check in an updater | [`llms.md`](../../packages/release-signing/llms.md), [release signing guide](release-signing.md) |

The Rust side, `mbr-contract-kit`, is covered in its
[README](../../crates/mbr-contract-kit/README.md).

## Install

Pin every package to the same git tag. pnpm's `path:` selects the package directory inside the
repository:

```json
{
  "dependencies": {
    "@mbround18/api-client": "github:mbround18/mbround18-shared#v0.6.5&path:packages/api-client",
    "@mbround18/auth-client": "github:mbround18/mbround18-shared#v0.6.5&path:packages/auth-client",
    "@mbround18/contracts": "github:mbround18/mbround18-shared#v0.6.5&path:packages/contracts"
  },
  "devDependencies": {
    "@mbround18/vite-config": "github:mbround18/mbround18-shared#v0.6.5&path:packages/vite-config",
    "@mbround18/playwright-config": "github:mbround18/mbround18-shared#v0.6.5&path:packages/playwright-config",
    "@mbround18/wasm-loader": "github:mbround18/mbround18-shared#v0.6.5&path:packages/wasm-loader"
  }
}
```

`auth-client` depends on `api-client` and `contracts` through `workspace:*`. pnpm cannot resolve
`workspace:*` inside a git dependency, so if you use `auth-client`, point those two names at the
same tag in your `pnpm-workspace.yaml`. Git sub-dependencies also have to be allowed:

```yaml
blockExoticSubdeps: false
overrides:
  "@mbround18/contracts": "github:mbround18/mbround18-shared#v0.6.5&path:packages/contracts"
  "@mbround18/api-client": "github:mbround18/mbround18-shared#v0.6.5&path:packages/api-client"
```

Without the overrides, `pnpm install` fails with "Cannot resolve package from workspace". With
them but without `blockExoticSubdeps: false`, it fails with "Exotic dependency … is not allowed
in subdependencies". `api-client`, `a11y`, `contracts`, `vite-config`, `playwright-config`, `release-signing` and
`wasm-loader` have no
`@mbround18/*` dependencies and need neither setting. When you bump the tag, bump it on every
line.

Peer dependencies you install yourself:

| Package | Peers |
|---|---|
| `api-client` | `urql` 5, `@urql/core` 6, `@urql/exchange-graphcache` 9, `wonka` 6 |
| `auth-client` | `react` 19, `urql` 5, `@urql/core` 6, `wonka` 6 |
| `vite-config` | `vite` ^8.3.6, `@vitejs/plugin-react` ^6.2.1 |
| `wasm-loader` | `vite` ^8.3.6 (for the `./vite` subpath) |
| `playwright-config` | `@playwright/test` ^1.65 |
| `offline` | `react` 19 (optional, for the hooks) |

## TypeScript settings

The packages' types come from `src/*.ts`, so your compiler type-checks their source. The ones Node
loads itself (`a11y`, `playwright-config`, `release-signing`, `vite-config`, `wasm-loader`) run from generated
JavaScript in `lib/`, so they need no `--configLoader` flag. The presets import their own files with a `.ts` extension. Use a bundler-style `tsconfig.json`:

```json
{
  "compilerOptions": {
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "allowImportingTsExtensions": true,
    "noEmit": true,
    "jsx": "react-jsx",
    "strict": true
  }
}
```

Vite transpiles the packages without extra config. Vitest does not transform files under
`node_modules` by default, so inline the scope:

```ts
// vitest.config.ts
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: { server: { deps: { inline: [/@mbround18\//] } } },
});
```

## `vite.config.ts`

```ts
import { defineConfig, mergeConfig } from "vite";
import { vitePreset } from "@mbround18/vite-config";
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";

export default defineConfig(({ command }) =>
  mergeConfig(
    vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }),
    { plugins: [...viteWasmAlias("@acme/my-wasm", "../../packages/my-wasm/pkg", "src/wasm-stub.ts")] },
  ),
);
```

- Pass `command` through. Brotli runs only for `build`.
- The dev server proxies `/graphql` and `/auth` to `apiOrigin`. Set `proxyPaths` to change the
  list, `codeSplitting: { d3: true }` for a `vendor-d3` chunk and `warmup` for your route files.
- `viteWasmAlias` returns `Plugin[]`, so spread it. It checks for `pkg/package.json` when the
  config loads. If the file exists it registers `vite-plugin-wasm` and the import resolves
  normally, so the wasm-pack package must also be a dependency (for example
  `"@acme/my-wasm": "link:../../packages/my-wasm/pkg"`). If it is missing, the import resolves to
  the stub and the build prints a warning. Relative paths are resolved against the directory
  `vite` runs in. Drop the second argument of `mergeConfig` if the app has no WASM.
- The CSP check fails the build on inline scripts, `on*=` handlers, `style=` attributes and
  `data:` or `javascript:` URLs in the built HTML.

## `playwright.config.ts`

```ts
import { definePlaywrightConfig } from "@mbround18/playwright-config";

export default definePlaywrightConfig({
  featureAreas: ["smoke", "auth", "api", "wasm"],
  port: Number(process.env.PORT ?? 8080),
  command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist",
  strictPortFlag: false,
  cwd: "../..",
});
```

This is the reference app's config: Playwright starts the Rust service, which serves the built
SPA. Rust services built on `mbr-config` accept `--port` but not `--strictPort`, and clap rejects
unknown flags, so set `strictPortFlag: false`. The bind fails on a busy port anyway. Playwright
runs the command from the config's directory, so `cwd: "../.."` lets the `--static-dir` path
resolve from the repository root. A Vite-served app keeps the default and passes
`command: "pnpm exec vite preview"`.

- Put specs in `tests/e2e/<area>/`. Each area is a project, so `pnpm exec playwright test
  --project smoke` runs one area. Tests tagged `@serial` run last, one at a time.
- `.e2e-env/default.env` holds non-secret defaults (`BASE_URL`, `PORT`). `E2E_PROJECT=staging`
  loads `.e2e-env/staging.env` instead, and a missing named file is an error. Commit only
  `default.env`, and inject secrets through the CI environment.
- The config never reuses a running server, so stop your dev server before a run.

## The app

```tsx
// src/client.ts
import { cacheExchange } from "@urql/exchange-graphcache";
import { fetchExchange } from "@urql/core";
import { createApiClient } from "@mbround18/api-client";
import { accessEventsFor, createUnauthenticatedStore, urqlAuthExchange } from "@mbround18/auth-client";
import { CONTRACT_SDL_HASH } from "@mbround18/contracts";

export const store = createUnauthenticatedStore();
export const client = createApiClient({
  events: accessEventsFor(store),
  request: { contractHash: CONTRACT_SDL_HASH },
  // optional: the default is graphcache, the error exchange and fetchExchange
  exchanges: [cacheExchange({}), urqlAuthExchange(store), fetchExchange],
});
```

```tsx
// src/main.tsx
<Provider value={client}>
  <AuthGate store={store} fallback={<p>Redirecting to sign-in…</p>}>
    <Suspense fallback={null}><Routes /></Suspense>
  </AuthGate>
</Provider>
```

- The gate sends the browser to `/auth/login?return_to=<path>` once per page load, however many
  requests fail at the same time.
- `useMe()` reads the GraphQL `me` field. Its default document is `MeDocument` from
  `@mbround18/contracts`, which matches the reference service's `me: Me` query. If your schema's
  `me` differs, generate your own document and call `useMe(MyMeDocument)`.
- Load route pages with `React.lazy`, and WASM with `createLazyWasm(() => import("@acme/my-wasm"))`.
  The WASM is fetched on first use, and a failed load is retried on the next call.

## Your service's contract

`@mbround18/contracts` holds this repository's reference contract. A service repository keeps
its own contracts package and reuses the tooling:

1. A schema crate with `mbr-contract-kit` features `graphql`, `ts` and `wasm`, plus an
   `export_bindings` test that calls `export_ts` (see the kit
   [README](../../crates/mbr-contract-kit/README.md)).
2. `codegen.ts` built with `defineCodegen` from `@mbround18/contracts/codegen`. Its scalar map is
   fixed (`DateTime`, `UUID`, `JSON`, `BigInt`) with `strictScalars`. A schema with other custom
   scalars keeps its own codegen config.
3. A vendored `mk/bindings.mk` with `BINDINGS_CRATES`, `CONTRACTS_PKG` and `CONTRACTS_NAME` set,
   and `bindings-check wasm-check` in `make check`. `make bindings` also runs the contracts
   package's `contract-hash` script, so the package needs one (copy
   `packages/contracts/scripts/contract-hash.ts`).

Commit the generated files. `make bindings-check` fails CI when a committed file is stale.

## Upgrading

Breaking changes are listed in [`CHANGELOG.md`](../../CHANGELOG.md) with the migration step.
Bump the tag on every `@mbround18/*` line and in the overrides, run `pnpm install`, then your
type check and tests.
