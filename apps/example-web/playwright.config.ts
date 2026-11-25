import { rmSync } from "node:fs";
import path from "node:path";
import { defineConfig } from "@playwright/test";
import type { PlaywrightTestConfig } from "@playwright/test";
import { definePlaywrightConfig, loadE2eEnv } from "@mbround18/playwright-config";

const envDir = path.join(import.meta.dirname, ".e2e-env");
// Load `.e2e-env/<E2E_PROJECT ?? default>.env` first so `PORT` below sees it.
loadE2eEnv(process.env.E2E_PROJECT, envDir);
const port = Number(process.env.PORT ?? 8080);

const preset = definePlaywrightConfig({
  featureAreas: ["smoke", "auth", "api", "wasm", "offline", "capture"],
  port,
  command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist",
  strictPortFlag: false,
  cwd: "../..",
  envDir,
});

// Uploaded files for this run only (`uploads.spec` would otherwise find last run's file and skip
// it). Cleared once, by the runner process: workers load this config too.
const uploadsDir = path.join(import.meta.dirname, ".e2e-uploads");
if (process.env.TEST_WORKER_INDEX === undefined) rmSync(uploadsDir, { recursive: true, force: true });

type WebServer = Extract<NonNullable<PlaywrightTestConfig["webServer"]>, { command: string }>;
const service = preset.webServer as WebServer;

/**
 * Test infrastructure, not product code: a fake OpenID issuer (`mbr-auth-testkit`'s wiremock
 * issuer, `apps/example-service/examples/fake_idp.rs`) on a random loopback port. Playwright
 * starts web servers in order and stores the named group as `process.env.OIDC_ISSUER`, which the
 * service below inherits.
 */
const fakeIdp: WebServer = {
  command: "cargo run -q -p example-service --example fake_idp",
  cwd: "../..",
  wait: { stdout: /fake-idp issuer (?<oidc_issuer>http:\/\/\S+)/ },
  reuseExistingServer: false,
  timeout: 180_000,
  stdout: "pipe",
  stderr: "pipe",
};

export default defineConfig({
  ...preset,
  // Every context signs in through the fake IdP as the same user, and the service keeps at most
  // 10 sessions per user (oldest evicted). More parallel workers than that turn into random 401s.
  workers: 8,
  webServer: [
    fakeIdp,
    {
      ...service,
      timeout: 180_000,
      env: {
        OIDC_CLIENT_ID: "test-client",
        OIDC_CLAIMS_PRESET: "generic",
        // 016 approval.spec: `#[require_approval]` needs passkeys on.
        PASSKEYS_ENABLED: "true",
        PUBLIC_ORIGIN: `http://localhost:${String(port)}`,
        UPLOADS_DIR: uploadsDir,
      },
    },
  ],
});
