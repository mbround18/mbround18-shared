import { defineConfig } from "vite";
import { vitePreset } from "@mbround18/vite-config";

export default defineConfig(({ command }) =>
  vitePreset({
    apiOrigin: process.env.API_ORIGIN ?? "http://127.0.0.1:8090",
    proxyPaths: ["/api"],
    csp: { check: true },
    command,
  }),
);
