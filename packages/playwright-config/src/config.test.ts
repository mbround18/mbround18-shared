import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { definePlaywrightConfig } from "./index.ts";
import type { PlaywrightPresetOptions } from "./index.ts";

let dir: string;

beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "playwright-config-cfg-"));
  await mkdir(path.join(dir, ".e2e-env"));
  // Start every test from a known environment; unstubAllEnvs restores the real one, including
  // keys dotenv writes, because each is stubbed (deleted) first.
  for (const key of ["CI", "E2E_PROJECT", "BASE_URL", "PORT"]) vi.stubEnv(key, undefined);
});

afterEach(async () => {
  vi.unstubAllEnvs();
  await rm(dir, { recursive: true, force: true });
});

const base = (): PlaywrightPresetOptions => ({
  featureAreas: ["smoke", "auth"],
  port: 4173,
  command: "pnpm exec vite preview",
  envDir: path.join(dir, ".e2e-env"),
});

describe("definePlaywrightConfig", () => {
  it("starts its own server on a strict port", () => {
    const config = definePlaywrightConfig(base());
    expect(config.webServer).toEqual({
      command: "pnpm exec vite preview --strictPort --port 4173",
      port: 4173,
      reuseExistingServer: false,
      timeout: 60_000,
      stdout: "pipe",
      stderr: "pipe",
    });
  });

  it("omits --strictPort for servers that do not take it and passes cwd", () => {
    const config = definePlaywrightConfig({
      ...base(),
      port: 8080,
      command: "cargo run -q -p example-service -- --static-dir dist",
      strictPortFlag: false,
      cwd: "../..",
    });
    expect(config.webServer).toMatchObject({
      command: "cargo run -q -p example-service -- --static-dir dist --port 8080",
      cwd: "../..",
      reuseExistingServer: false,
    });
  });

  it("uses local defaults outside CI", () => {
    const config = definePlaywrightConfig(base());
    expect(config.fullyParallel).toBe(true);
    expect(config.forbidOnly).toBe(false);
    expect(config.retries).toBe(0);
    expect(config.reporter).toBe("list");
    expect(config.testDir).toBe("tests/e2e");
    expect(config.use).toEqual({ baseURL: "http://localhost:4173", trace: "retain-on-failure", screenshot: "only-on-failure" });
    expect(config.projects?.map((p) => p.name)).toEqual(["smoke", "auth", "serial"]);
    expect("globalSetup" in config).toBe(false);
  });

  it("tightens behaviour under CI", () => {
    vi.stubEnv("CI", "true");
    const config = definePlaywrightConfig(base());
    expect(config.forbidOnly).toBe(true);
    expect(config.retries).toBe(1);
    expect(config.reporter).toEqual([["github"], ["html", { open: "never" }]]);
  });

  it("reads BASE_URL from the env file before computing baseURL", async () => {
    await writeFile(path.join(dir, ".e2e-env", "staging.env"), "BASE_URL=https://staging.example\n");
    vi.stubEnv("E2E_PROJECT", "staging");
    expect(definePlaywrightConfig(base()).use?.baseURL).toBe("https://staging.example");
  });

  it("fails when E2E_PROJECT names a missing file", () => {
    vi.stubEnv("E2E_PROJECT", "nope");
    expect(() => definePlaywrightConfig(base())).toThrow(/E2E env file not found: .*nope\.env/);
  });

  it("prefers an explicit baseURL", async () => {
    await writeFile(path.join(dir, ".e2e-env", "default.env"), "BASE_URL=https://from-file\n");
    expect(definePlaywrightConfig({ ...base(), baseURL: "http://explicit:1" }).use?.baseURL).toBe("http://explicit:1");
  });

  it("passes globalSetup and globalTeardown through", () => {
    const config = definePlaywrightConfig({ ...base(), globalSetup: "./setup.ts", globalTeardown: "./teardown.ts", testRoot: "e2e" });
    expect(config.globalSetup).toBe("./setup.ts");
    expect(config.globalTeardown).toBe("./teardown.ts");
    expect(config.testDir).toBe("e2e");
    expect(config.projects?.[0]?.testDir).toBe("e2e/smoke");
  });
});
