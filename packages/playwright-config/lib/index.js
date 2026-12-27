// Generated from src/index.ts by `make node-js`. Do not edit.
import { devices } from "@playwright/test";
import { loadE2eEnv } from "./env.js";
export { loadE2eEnv } from "./env.js";
/** Chromium flags for software WebGL (`gpu: "angle"`). */
export const GPU_ANGLE_ARGS = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"];
const DEVICE = {
    chromium: "Desktop Chrome",
    firefox: "Desktop Firefox",
    webkit: "Desktop Safari",
};
const SERIAL = /@serial/;
function use(browser, gpu) {
    const args = browser === "chromium" && gpu === "angle" ? [...GPU_ANGLE_ARGS] : [];
    return { ...devices[DEVICE[browser]], launchOptions: { args } };
}
/**
 * One project per feature area (tests tagged `@serial` excluded) plus a `serial` project that
 * runs every `@serial` test with one worker after all feature projects. Run one area with
 * `playwright test --project <area>`.
 */
export function defineProjects(featureAreas, opts = {}) {
    const testRoot = opts.testRoot ?? "tests/e2e";
    const browsers = opts.browsers?.length ? opts.browsers : ["chromium"];
    const [first = "chromium"] = browsers;
    const single = browsers.length === 1;
    const features = featureAreas.flatMap((area) => browsers.map((browser) => ({
        name: single ? area : `${area}-${browser}`,
        testDir: `${testRoot}/${area}`,
        grepInvert: SERIAL,
        use: use(browser, opts.gpu),
    })));
    const serial = {
        name: "serial",
        testDir: testRoot,
        grep: SERIAL,
        workers: 1,
        dependencies: features.map((p) => p.name ?? ""),
        use: use(first, opts.gpu),
    };
    return [...features, serial];
}
/**
 * The shared Playwright config: loads `.e2e-env/${E2E_PROJECT ?? "default"}.env`, then builds
 * projects per feature area and a `webServer` that never reuses an existing server.
 */
export function definePlaywrightConfig(opts) {
    loadE2eEnv(process.env.E2E_PROJECT, opts.envDir);
    const ci = Boolean(process.env.CI);
    const baseURL = opts.baseURL ?? process.env.BASE_URL ?? `http://localhost:${String(opts.port)}`;
    const reporter = ci ? [["github"], ["html", { open: "never" }]] : "list";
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
