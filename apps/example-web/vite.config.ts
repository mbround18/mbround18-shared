import { existsSync } from "node:fs";
import path from "node:path";
import { defineConfig, mergeConfig } from "vite";
import { offlineShell, vitePreset } from "@mbround18/vite-config";
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";

// `packages/offline/wasm` is wasm-pack output (`make offline-wasm`), not a workspace package, so
// name it here when it is built; otherwise `viteWasmAlias` points the import at the stub.
const offlineWasm = path.resolve(import.meta.dirname, "../../packages/offline/wasm/mbr_offline.js");
// Likewise `packages/capture/wasm` (`make capture-wasm`).
const captureWasm = path.resolve(import.meta.dirname, "../../packages/capture/wasm/mbr_capture.js");
const alias = {
  ...(existsSync(offlineWasm) ? { "@mbround18/offline-wasm": offlineWasm } : {}),
  ...(existsSync(captureWasm) ? { "@mbround18/capture-wasm": captureWasm } : {}),
};

export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }), {
    plugins: [
      // Opt-in offline app shell: emits `sw.js` (build only); `main.tsx` registers it.
      offlineShell(),
      // Paths are relative to this app; without a wasm-pack build the typed stub is used.
      ...viteWasmAlias("@mbround18/example-wasm", "../../packages/example-wasm/pkg", "src/wasm-stub.ts", {
        root: import.meta.dirname,
      }),
      ...viteWasmAlias("@mbround18/offline-wasm", "../../packages/offline/wasm", "../../packages/offline/src/wasm-stub.ts", {
        root: import.meta.dirname,
      }),
      ...viteWasmAlias("@mbround18/capture-wasm", "../../packages/capture/wasm", "../../packages/capture/src/wasm-stub.ts", {
        root: import.meta.dirname,
      }),
    ],
    resolve: { alias },
    build: { manifest: true },
  }),
);
