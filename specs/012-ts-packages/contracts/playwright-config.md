# Contract: @mbround18/playwright-config

## `defineProjects(featureAreas, opts)`

For `featureAreas = ["auth", "dashboard"]`, `testRoot = "tests/e2e"`, `browsers = ["chromium"]`:

```ts
[
  { name: "auth",      testDir: "tests/e2e/auth",      grepInvert: /@serial/, use: { ...devices["Desktop Chrome"], launchOptions: { args: gpuArgs } } },
  { name: "dashboard", testDir: "tests/e2e/dashboard", grepInvert: /@serial/, use: { ... } },
  { name: "serial",    testDir: "tests/e2e",           grep: /@serial/, workers: 1, dependencies: ["auth", "dashboard"], use: { ... } },
]
```

- With several `browsers`, feature projects are named `<area>-<browser>` and `serial` depends on all of them; `serial` runs on the first browser only.
- `gpu: "angle"` → `gpuArgs = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]`; `"none"`/unset → `[]`.
- `featureAreas = []` → only `serial` with `dependencies: []`.
- Every project is independently runnable: `playwright test --project <name>`.

## `definePlaywrightConfig(opts)`

Order of evaluation (matters for `baseURL`):

1. `loadE2eEnv(process.env.E2E_PROJECT)`: path `.e2e-env/${E2E_PROJECT ?? "default"}.env`; if the file exists, `dotenv.config({ path, override: false })`; if `E2E_PROJECT` is set and the file is missing → `throw new Error("E2E env file not found: <path>")`; if unset and missing → no-op.
2. `baseURL = opts.baseURL ?? process.env.BASE_URL ?? \`http://localhost:${opts.port}\``.
3. Returns:

```ts
{
  testDir: opts.testRoot ?? "tests/e2e",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : "list",
  use: { baseURL, trace: "retain-on-failure", screenshot: "only-on-failure" },
  projects: defineProjects(opts.featureAreas, opts),
  webServer: { command: `${opts.command} --strictPort --port ${opts.port}`, port: opts.port, reuseExistingServer: false, timeout: 60_000, stdout: "pipe", stderr: "pipe" },
  globalSetup: opts.globalSetup, globalTeardown: opts.globalTeardown,
}
```

`reuseExistingServer` is fixed `false`: a server already on the port fails the run instead of testing an unknown build.

## Example-web usage

```ts
export default definePlaywrightConfig({
  featureAreas: ["smoke", "auth", "api", "wasm"],
  port: Number(process.env.PORT ?? 8080),
  command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist",
});
```
`.e2e-env/default.env` sets `BASE_URL=http://localhost:8080` and `PORT=8080`. Root `pnpm e2e` builds example-web then runs all projects; `pnpm e2e --project smoke` runs one area.

## Verified by `packages/playwright-config/src/projects.test.ts`

Project names/dirs/greps/dependencies as above; env file precedence and the missing-file error; `webServer.command` string; `baseURL` from `BASE_URL` after env load; `gpu` args presence/absence.
