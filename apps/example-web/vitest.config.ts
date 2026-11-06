import { configDefaults, defineConfig } from "vitest/config";

export default defineConfig({
  // `tests/e2e` is Playwright's (`pnpm e2e`), not Vitest's.
  test: { passWithNoTests: true, restoreMocks: true, exclude: [...configDefaults.exclude, "tests/e2e/**"] },
});
