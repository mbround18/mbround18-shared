# Contract: @mbround18/vite-config

`vitePreset(opts)` returns this `UserConfig`; apps spread it and may override any field except
where marked **fixed** (overriding those is a lint error in the example app's review checklist,
not enforced at runtime).

```ts
{
  plugins: [
    react(),
    ...(opts.command === "build" ? [brotliPlugin()] : []),
    ...(opts.csp?.check ? [cspCheckPlugin()] : []),
  ],
  server: {
    proxy: Object.fromEntries((opts.proxyPaths ?? ["/graphql", "/auth"]).map(p =>
      [p, { target: opts.apiOrigin, changeOrigin: true, ws: true, secure: false }])),
    warmup: { clientFiles: opts.warmup ?? ["./src/main.tsx"] },
    strictPort: true,
  },
  preview: { strictPort: true },
  build: {
    assetsInlineLimit: 0,                 // fixed (CSP: no data: URLs)
    chunkSizeWarningLimit: 250,
    sourcemap: true,
    target: "es2022",
    rolldownOptions: { output: { codeSplitting: { groups: [
      { name: "vendor-react", test: /node_modules[\\/](react|react-dom|react-router)[\\/]/ },
      { name: "vendor-urql",  test: /node_modules[\\/](urql|@urql[\\/]|graphql)[\\/]?/ },
      ...(opts.codeSplitting?.d3 ? [{ name: "vendor-d3", test: /node_modules[\\/](d3|d3-.*)[\\/]/ }] : []),
      ...Object.entries(opts.codeSplitting?.extra ?? {}).map(([name, pkgs]) => ({ name: `vendor-${name}`, test: pkgsToRegex(pkgs) })),
    ] } } },
  },
}
```

## Plugins

- `brotliPlugin({ minSize = 1024, quality = 11 })`: `apply: "build"`, `closeBundle` walks `build.outDir`, writes `<file>.br` for `.js .mjs .css .html .svg .json .wasm` above `minSize`, never deletes originals, logs one summary line (`n files, x KiB → y KiB`). Not registered in `serve`.
- `cspCheckPlugin()`: `generateBundle` scans every emitted `.html` asset for `<script` without `src=`, any ` on[a-z]+=` attribute, `javascript:` or `data:` URLs in `src`/`href`, and `style=` attributes; on a hit calls `this.error("CSP check failed in <file>: <reason>")`. Also fails if `build.assetsInlineLimit !== 0`.

## Conventions the preset documents (README)

- Routes: `React.lazy(() => import("./pages/<Name>"))` under one `<Suspense fallback>`; shared vendor groups above keep route chunks small.
- Output: `vite build` → `dist/`, served by the Rust binary via `--static-dir dist` (`STATIC_DIR`); never embedded.
- `vite.config.ts` shape: `export default defineConfig(({ command }) => vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", command }));`

## Verified by (`packages/vite-config/src/preset.test.ts` + example-web build)

Proxy entries present with `ws: true`; `assetsInlineLimit === 0`; `chunkSizeWarningLimit === 250`; groups `vendor-react`, `vendor-urql` always, `vendor-d3` only with `d3: true`; `brotliPlugin` only when `command === "build"`; example-web `dist/` contains a `.br` for every `.js`/`.css` and `dist/.vite/manifest.json` names `vendor-react` and `vendor-urql`.
