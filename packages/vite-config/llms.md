## Purpose
The shared Vite 8 (Rolldown) config for mbround18 React apps. `vitePreset(opts)` returns a `UserConfig` with `@vitejs/plugin-react`. `/graphql` and `/auth` are proxied to `apiOrigin` with `ws: true` (set `proxyPaths` to replace the list). Vendor chunks go through `build.rolldownOptions.output.codeSplitting.groups`: `vendor-react` and `vendor-urql`, plus `vendor-d3` and `vendor-<name>` on request. Output is hardened: `assetsInlineLimit: 0`, `chunkSizeWarningLimit: 250`, sourcemaps, `es2022`, strict ports. `brotliPlugin` writes `.br` siblings at build time. `cspCheckPlugin` fails the build when the emitted HTML would need `unsafe-inline` or `data:`.

## When not to use
- Do not use for apps that are not React. The preset always registers `@vitejs/plugin-react`.
- Do not set `build.assetsInlineLimit` above `0` to save requests. Inlined assets become `data:` URLs, which the CSP forbids, and the CSP check fails the build.
- Do not embed `dist/` in a Rust binary. Serve it with `--static-dir` / `STATIC_DIR`.
- Do not use for library builds (`build.lib`). The vendor groups and the HTML check assume an app.

## Features
- `vitePreset({ apiOrigin, proxyPaths?, codeSplitting?: { d3?, extra? }, csp?: { check? }, warmup?, command? })` returns a `UserConfig`. Pass `command` from `defineConfig((env) => …)`. Brotli is registered only for `"build"`.
- `VENDOR_GROUPS` (`react`, `urql`, `d3` package lists) and `packagesToRegex(pkgs)`. `@scope/*` and `name-*` are wildcards. Matches work under pnpm and with Windows separators.
- `brotliPlugin({ minSize = 1024, quality = 11 })` (`apply: "build"`). In `closeBundle` it writes `<file>.br` for `.js .mjs .css .html .svg .json .wasm` files strictly larger than `minSize`. Originals are kept. It logs `brotli: n files, x KiB → y KiB` and is skipped when the build failed. `brotliDir(dir, opts)` is the same step as a plain function, returning `{ files, bytesIn, bytesOut }`.
- `cspCheckPlugin()` (`enforce: "post"`, `generateBundle` with `order: "post"`). It fails with `CSP check failed in <file>: <reasons>` for an inline `<script>`, an `on*=` handler, `javascript:` or `data:` in `src`/`href`, or a `style=` attribute. It also fails if `assetsInlineLimit !== 0`. `findCspViolations(html)` returns the reasons as an array.

## Environment
None read by the package. Apps conventionally pass `process.env.API_ORIGIN ?? "http://localhost:8080"` as `apiOrigin`.

## Wiring example
```ts
// vite.config.ts
import { defineConfig, mergeConfig } from "vite";
import { vitePreset } from "@mbround18/vite-config";

export default defineConfig(({ command }) =>
  mergeConfig(
    vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }),
    { build: { manifest: true } },
  ),
);

// src/main.tsx: one lazy chunk per route, under one <Suspense>
const Home = lazy(() => import("./pages/Home"));
```

## Test adapter
No runtime test helpers; the preset is plain data, so assert on the returned `UserConfig` directly. `findCspViolations(html)` and `brotliDir(tmpDir, { minSize })` test the two plugins' logic without Vite. To drive a plugin hook, call `plugin.configResolved` with a stub `{ root, build: { outDir, assetsInlineLimit }, logger: { info } }`, then `closeBundle` / `generateBundle.handler` with `this = { error }`. Consumers outside the workspace need Vitest `server.deps.inline: [/@mbround18\//]` because the package ships TypeScript source.
