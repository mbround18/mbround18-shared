import { defineConfig, mergeConfig } from "vite";
import { vitePreset } from "@mbround18/vite-config";
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";

export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }), {
    plugins: [
      // Paths are relative to this app; without a wasm-pack build the typed stub is used.
      ...viteWasmAlias("@mbround18/example-wasm", "../../packages/example-wasm/pkg", "src/wasm-stub.ts", {
        root: import.meta.dirname,
      }),
    ],
    build: { manifest: true },
  }),
);
