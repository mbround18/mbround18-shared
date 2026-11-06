# @mbround18/vite-config

The shared Vite 8 config for mbround18 React apps: dev proxy to the API, vendor chunks, Brotli
precompression, and a CSP check on the built HTML.

## Use

```ts
// vite.config.ts
import { defineConfig } from "vite";
import { vitePreset } from "@mbround18/vite-config";

export default defineConfig(({ command }) =>
  vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }),
);
```

Pass `command` through. Brotli runs only when `command === "build"`.

## What you get

- `/graphql` and `/auth` proxied to `apiOrigin`, with websockets. Set `proxyPaths` to replace the list.
- `vendor-react` and `vendor-urql` chunks. Add `codeSplitting: { d3: true }` for `vendor-d3`, or
  `codeSplitting: { extra: { charts: ["recharts", "@visx/*"] } }` for `vendor-charts`.
- A `.br` file next to every `.js`, `.mjs`, `.css`, `.html`, `.svg`, `.json` and `.wasm` file
  larger than 1 KiB in `dist/`. Smaller files get none.
- `build.assetsInlineLimit: 0`, so assets are never inlined as `data:` URLs. With
  `csp: { check: true }`, the build fails if the built HTML has an inline `<script>`, an `on*=`
  handler, a `style=` attribute, or a `javascript:` or `data:` URL.
- `chunkSizeWarningLimit: 250`, sourcemaps, `target: "es2022"`, strict ports for `dev` and `preview`.

## Routes

Load every route with `React.lazy` under one `<Suspense>`. The vendor chunks keep route chunks small.

```tsx
const Home = lazy(() => import("./pages/Home"));
const Wasm = lazy(() => import("./pages/Wasm"));
<Suspense fallback={<p>Loading…</p>}><Routes>…</Routes></Suspense>
```

## Serving

`vite build` writes `dist/`. The Rust service serves that directory from `--static-dir dist`
(or `STATIC_DIR`). Assets are never embedded in the binary.

## Overriding a field

Merge your changes on top with `mergeConfig`:

```ts
export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin: "http://localhost:8080", command }), { build: { manifest: true } }),
);
```

Leave `build.assetsInlineLimit` at `0`. If you change it, the CSP check fails the build.

## Testing with Vitest

This package ships TypeScript source. Consumers outside this workspace need
`test.server.deps.inline: [/@mbround18\//]` in their Vitest config.
