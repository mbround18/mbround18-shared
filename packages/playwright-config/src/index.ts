import { devices } from "@playwright/test";
import type { PlaywrightTestConfig, ReporterDescription } from "@playwright/test";
import { loadE2eEnv } from "./env.ts";

export { loadE2eEnv } from "./env.ts";
export type { E2eEnvResult } from "./env.ts";

export type Browser = "chromium" | "firefox" | "webkit";

/** One entry of `PlaywrightTestConfig["projects"]`. */
export type PresetProject = NonNullable<PlaywrightTestConfig["projects"]>[number];

export interface ProjectsOptions {
  /** Directory holding one sub-directory per feature area. Default `"tests/e2e"`. */
  readonly testRoot?: string;
  /** Default `["chromium"]`. With more than one, feature projects are named `<area>-<browser>`. */
  readonly browsers?: readonly Browser[];
  /** `"angle"` adds SwiftShader flags to Chromium for WebGL in headless CI. Default `"none"`. */
  readonly gpu?: "none" | "angle";
}

/** Chromium flags for software WebGL (`gpu: "angle"`). */
export const GPU_ANGLE_ARGS: readonly string[] = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"];

const DEVICE: Readonly<Record<Browser, keyof typeof devices>> = {
  chromium: "Desktop Chrome",
  firefox: "Desktop Firefox",
  webkit: "Desktop Safari",
};

const SERIAL = /@serial/;

function use(browser: Browser, gpu: ProjectsOptions["gpu"]): NonNullable<PresetProject["use"]> {
  const args = browser === "chromium" && gpu === "angle" ? [...GPU_ANGLE_ARGS] : [];
  return { ...devices[DEVICE[browser]], launchOptions: { args } };
}

/**
 * One project per feature area (tests tagged `@serial` excluded) plus a `serial` project that
 * runs every `@serial` test with one worker after all feature projects. Run one area with
 * `playwright test --project <area>`.
 */
export function defineProjects(featureAreas: readonly string[], opts: ProjectsOptions = {}): PresetProject[] {
  const testRoot = opts.testRoot ?? "tests/e2e";
  const browsers: readonly Browser[] = opts.browsers?.length ? opts.browsers : ["chromium"];
  const [first = "chromium"] = browsers;
  const single = browsers.length === 1;
  const features = featureAreas.flatMap((area) =>
    browsers.map((browser): PresetProject => ({
      name: single ? area : `${area}-${browser}`,
      testDir: `${testRoot}/${area}`,
      grepInvert: SERIAL,
      use: use(browser, opts.gpu),
    })),
  );
  const serial: PresetProject = {
    name: "serial",
    testDir: testRoot,
    grep: SERIAL,
    workers: 1,
    dependencies: features.map((p) => p.name ?? ""),
    use: use(first, opts.gpu),
  };
  return [...features, serial];
}

export interface PlaywrightPresetOptions extends ProjectsOptions {
  readonly featureAreas: readonly string[];
  readonly port: number;
  /** Command that serves the built app, e.g. `"pnpm exec vite preview"`; `--port <port>` is appended. */
  readonly command: string;
  /**
   * Append `--strictPort` before `--port` (Vite's flag). Default `true`. Set `false` for servers
   * that reject unknown flags and fail on a busy port anyway (e.g. the Rust example service).
   */
  readonly strictPortFlag?: boolean;
  /** Working directory for `command`. Default: the config file's directory. */
  readonly cwd?: string;
  /** Default `process.env.BASE_URL ?? http://localhost:<port>`, evaluated after the env file loads. */
  readonly baseURL?: string;
  /** Directory of `<project>.env` files. Default `".e2e-env"` (relative to the working directory). */
  readonly envDir?: string;
  readonly globalSetup?: string;
  readonly globalTeardown?: string;
}

/**
 * The shared Playwright config: loads `.e2e-env/${E2E_PROJECT ?? "default"}.env`, then builds
 * projects per feature area and a `webServer` that never reuses an existing server.
 */
export function definePlaywrightConfig(opts: PlaywrightPresetOptions): PlaywrightTestConfig {
  loadE2eEnv(process.env.E2E_PROJECT, opts.envDir);
  const ci = Boolean(process.env.CI);
  const baseURL = opts.baseURL ?? process.env.BASE_URL ?? `http://localhost:${String(opts.port)}`;
  const reporter: ReporterDescription[] | "list" = ci ? [["github"], ["html", { open: "never" }]] : "list";
  const portFlags = opts.strictPortFlag === false ? `--port ${String(opts.port)}` : `--strictPort --port ${String(opts.port)}`;
  return {
    testDir: opts.testRoot ?? "tests/e2e",
    fullyParallel: true,
    forbidOnly: ci,
    retries: ci ? 1 : 0,
    reporter,
    use: { baseURL, trace: "retain-on-failure", screenshot: "only-on-failure" },
    projects: defineProjects(opts.featureAreas, opts),
    webServer: {
      command: `${opts.command} ${portFlags}`,
      port: opts.port,
      reuseExistingServer: false,
      timeout: 60_000,
      stdout: "pipe",
      stderr: "pipe",
      ...(opts.cwd === undefined ? {} : { cwd: opts.cwd }),
    },
    ...(opts.globalSetup === undefined ? {} : { globalSetup: opts.globalSetup }),
    ...(opts.globalTeardown === undefined ? {} : { globalTeardown: opts.globalTeardown }),
  };
}
