## Purpose
Lazy loading for wasm-pack (`--target web`) packages, plus a Vite plugin that keeps the app building before the WASM exists. `createLazyWasm(load, wasmUrl?)` returns a getter. Concurrent callers share one `import()` and one `init`. A failed import or init clears the cache, so the next call retries. `viteWasmAlias(name, pkgPath, stubPath)` (subpath `./vite`) checks for `pkgPath/package.json`. If it is missing, the plugin aliases `name` to a typed stub and warns once. If it is present, `vite-plugin-wasm` is registered.

## When not to use
- Do not use it to share types between Rust and TS. Plain shapes come from `@mbround18/contracts` (ts-rs) and need no `.wasm` download. Use WASM only when behaviour, such as validators or parsers, has to run in the browser.
- Do not call `init` yourself in addition to `createLazyWasm`. It already runs `default()` exactly once.
- Do not ship the stub to production unknowingly: CI jobs that build the real app must produce `pkg/` first, and the build warning names the stub path.
- Do not use for `--target bundler` or `nodejs` output; those have no `init` default export.

## Features
- `createLazyWasm<M>(load: () => Promise<WasmModule<M>>, wasmUrl?: string | URL): () => Promise<M>`. With `wasmUrl` it calls `default({ module_or_path: wasmUrl })`, which is wasm-bindgen's non-deprecated form. Without it, it calls `default()`. A module with no `default` is returned without init.
- Types: `InitFn`, `InitInput`, `WasmModule<M>`.
- `@mbround18/wasm-loader/vite`: `viteWasmAlias(name, pkgPath, stubPath, { root? }): Plugin[]`. Paths resolve against `root`, which defaults to `process.cwd()`. The check runs when the function is called, so spread the result into `plugins`.

## Environment
None. Adopters build the WASM with `wasm-pack build --target web --profile wasm-release`. This repo's CI does not run wasm-pack; its gate is `make wasm-check`.

## Wiring example
```ts
// vite.config.ts
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";
export default defineConfig({
  plugins: [...viteWasmAlias("@mbround18/example-wasm", "../../packages/example-wasm/pkg", "src/wasm-stub.ts")],
});

// src/pages/Wasm.tsx
import { createLazyWasm } from "@mbround18/wasm-loader";
const loadWasm = createLazyWasm(() => import("@mbround18/example-wasm"));
const { validate } = await loadWasm();

// src/wasm-stub.ts: same exports as the generated module
export default async function init(): Promise<void> {}
export function validate(_input: string): boolean { return false; }
```

## Test adapter
No helpers are exported. Pass a fake `load` such as `() => Promise.resolve(Object.assign(mod, { default: vi.fn() }))` to count calls to `load` and `init`. Use `mockRejectedValueOnce` to exercise the retry. For the Vite plugin, give `viteWasmAlias` a temp-dir `root`, call the returned plugin's `config()` hook directly, and spy on `console.warn`.
