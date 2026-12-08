import { defineConfig } from "@playwright/test";

// The probes and `settle` measure real layout and real network traffic, so they run in
// Chromium. Pages are built with `page.setContent` and `page.route`: no server is started.
export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  reporter: process.env.CI ? [["github"]] : [["list"]],
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
