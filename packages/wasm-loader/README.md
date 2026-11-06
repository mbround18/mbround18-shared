# @mbround18/wasm-loader

Load a wasm-pack package lazily, and keep the app building on machines that cannot build the
WASM yet.

## Build the WASM (adopters)

```sh
wasm-pack build crates/my-validators --target web --profile wasm-release --out-dir ../../packages/my-wasm/pkg
```

`--target web` emits `pkg/package.json`, the `.d.ts` files and the default `init` export that
`createLazyWasm` calls. The schema crate's `wasm` feature (`mbr-contract-kit`) makes the crate
build for `wasm32`.

## Use

```ts
// vite.config.ts
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";

plugins: [...viteWasmAlias("@acme/my-wasm", "../../packages/my-wasm/pkg", "src/wasm-stub.ts")],
```

```ts
// src/wasm.ts
import { createLazyWasm } from "@mbround18/wasm-loader";

export const loadValidators = createLazyWasm(() => import("@acme/my-wasm"));
// later, in a route or event handler:
const { validate } = await loadValidators();
```

- Calls made at the same time share one import and one `init`.
- If the import or the `init` fails, the next call tries again. The page does not need a reload.
- `createLazyWasm(load, wasmUrl)` passes `{ module_or_path: wasmUrl }` to `init`.

## Stub file

When `pkg/package.json` is missing, `viteWasmAlias` points imports of the package name at the stub
and warns once. That keeps `vite build` and the type check green in CI jobs that have no Rust
toolchain. The stub must match the generated API:

```ts
// src/wasm-stub.ts
export default async function init(): Promise<void> {}
export function validate(_input: string): boolean { return false; }
```

When `pkg/` exists, `viteWasmAlias` registers `vite-plugin-wasm` instead. Relative paths are
resolved against the directory `vite` runs in. Pass `{ root }` as the fourth argument to change it.

## Testing with Vitest

This package ships TypeScript source. Consumers outside this workspace need
`test.server.deps.inline: [/@mbround18\//]` in their Vitest config.
