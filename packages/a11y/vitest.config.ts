import { defineConfig } from "vitest/config";

export default defineConfig({
  // e2e/*.spec.ts need a real browser and run under Playwright (`pnpm e2e`), not Vitest.
  test: { include: ["test/**/*.test.ts"], restoreMocks: true },
});
