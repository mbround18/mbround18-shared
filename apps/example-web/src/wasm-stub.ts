// Stands in for `@mbround18/example-wasm` until `packages/example-wasm/pkg` is built with
// wasm-pack (`viteWasmAlias` in vite.config.ts picks one or the other). Same exports.
import type { InitFn } from "@mbround18/wasm-loader";

/** wasm-bindgen's `--target web` init; the stub has nothing to load. */
const init: InitFn = () => Promise.resolve(undefined);
export default init;

/** Stub validator: accepts any non-empty input. */
export function validate(input: string): boolean {
  return input.length > 0;
}

/** `true` here, absent from the real module: lets the page say which one ran. */
export const isStub = true;
