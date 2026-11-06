import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm dev` proxies /api to the Rust service on :8080.
export default defineConfig({
  plugins: [react()],
  server: { proxy: { "/api": "http://localhost:8080" } },
  build: { outDir: "dist", manifest: true },
});
