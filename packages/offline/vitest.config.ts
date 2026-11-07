import { existsSync } from "node:fs";
import path from "node:path";
import { defineConfig } from "vitest/config";

// `@mbround18/offline-wasm` is the wasm-pack output when `make offline-wasm` has run, else the stub.
const built = path.resolve(import.meta.dirname, "wasm-node/mbr_offline.js");
const wasm = existsSync(built) ? built : path.resolve(import.meta.dirname, "src/wasm-stub.ts");

export default defineConfig({
  resolve: { alias: { "@mbround18/offline-wasm": wasm } },
  test: { passWithNoTests: true, restoreMocks: true },
});
