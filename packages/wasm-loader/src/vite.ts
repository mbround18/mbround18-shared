import { existsSync } from "node:fs";
import path from "node:path";
import type { Plugin } from "vite";
import wasm from "vite-plugin-wasm";

export interface WasmAliasOptions {
  /** Base for relative `pkgPath` / `stubPath`. Default `process.cwd()` (where `vite` runs). */
  readonly root?: string;
}

/**
 * Use the wasm-pack output at `pkgPath` when it exists, otherwise alias `name` to a typed stub.
 *
 * - `pkgPath/package.json` present → `[vite-plugin-wasm]`; imports of `name` resolve normally.
 * - absent → one plugin whose `config()` aliases `name` to `stubPath` and warns once, so
 *   `vite build` passes on machines without the Rust toolchain.
 *
 * The check runs when this function is called (Vite ignores plugins returned from `config()`),
 * so spread the result into `plugins`.
 */
export function viteWasmAlias(name: string, pkgPath: string, stubPath: string, opts: WasmAliasOptions = {}): Plugin[] {
  const root = path.resolve(opts.root ?? process.cwd());
  const manifest = path.resolve(root, pkgPath, "package.json");
  if (existsSync(manifest)) return [wasm() as Plugin];
  const stub = path.resolve(root, stubPath);
  let warned = false;
  return [
    {
      name: "mbround18:wasm-alias",
      enforce: "pre",
      config() {
        if (!warned) {
          warned = true;
          console.warn(`[wasm-loader] ${manifest} not found; resolving ${name} to stub ${stub}`);
        }
        return { resolve: { alias: { [name]: stub } } };
      },
    },
  ];
}
