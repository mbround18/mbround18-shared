import { existsSync } from "node:fs";
import path from "node:path";
import { defineConfig } from "vitest/config";

// `@mbround18/capture-wasm` is the wasm-pack output when `make capture-wasm` has run, else the stub.
const built = path.resolve(import.meta.dirname, "wasm-node/mbr_capture.js");
const wasm = existsSync(built) ? built : path.resolve(import.meta.dirname, "src/wasm-stub.ts");

export default defineConfig({
  resolve: { alias: { "@mbround18/capture-wasm": wasm } },
  test: { passWithNoTests: true, restoreMocks: true },
});
