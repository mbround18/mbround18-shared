## Purpose
Playwright suites split by feature area, from one call. `definePlaywrightConfig(opts)` loads `.e2e-env/${E2E_PROJECT ?? "default"}.env` first and then computes `baseURL`. It returns a `PlaywrightTestConfig` with one project per feature area (`testDir: <testRoot>/<area>`, `@serial` tests excluded) and a `serial` project (`grep: /@serial/`, `workers: 1`, which depends on every feature project). Its `webServer` runs `<command> --strictPort --port <port>` with `reuseExistingServer: false`. `defineProjects` and `loadE2eEnv` are exported on their own.

## When not to use
- Do not use for unit or component tests. Those belong in Vitest.
- Do not point it at a server you started by hand. `reuseExistingServer` is fixed `false`, so a busy port fails the run on purpose.
- Do not put secrets in a committed `.e2e-env/*.env`. Commit only non-secret defaults (`BASE_URL`, `PORT`) and inject credentials through the CI environment, which the file never overrides.

## Features
- `definePlaywrightConfig({ featureAreas, port, command, strictPortFlag?, cwd?, baseURL?, envDir?, testRoot?, browsers?, gpu?, globalSetup?, globalTeardown? })`. Its fields: `fullyParallel: true`, `forbidOnly` and `retries: 1` under `CI`, reporters `github` + `html` (`open: "never"`) in CI and `list` locally, `trace: "retain-on-failure"`, `screenshot: "only-on-failure"`. `strictPortFlag: false` drops `--strictPort`, for servers such as the Rust services, which reject unknown flags and fail on a busy port anyway. `cwd` sets `webServer.cwd`.
- `defineProjects(featureAreas, { testRoot = "tests/e2e", browsers = ["chromium"], gpu = "none" })`. With several browsers, projects are named `<area>-<browser>`, and `serial` runs on the first browser. `gpu: "angle"` adds `GPU_ANGLE_ARGS` (`--use-angle=swiftshader --enable-unsafe-swiftshader`) to Chromium only. `[]` gives `serial` alone, with `dependencies: []`.
- `loadE2eEnv(project?, dir = ".e2e-env", env = process.env)` returns `{ path, loaded }`. It uses dotenv with `override: false` and `quiet: true`. It throws `E2E env file not found: <path>` only when a project is named and its file is missing. Names must match `[A-Za-z0-9_-][A-Za-z0-9._-]*`, so a name cannot escape `dir`.
- Types: `PresetProject`, `PlaywrightPresetOptions`, `ProjectsOptions`, `Browser`, `E2eEnvResult`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `E2E_PROJECT` | unset (`default`) | Picks `.e2e-env/<name>.env`; a named file that is missing is an error |
| `BASE_URL` | `http://localhost:<port>` | `use.baseURL` unless `opts.baseURL` is given; may come from the env file |
| `CI` | unset | Truthy enables `forbidOnly`, one retry and CI reporters |
| `PORT` | none | Read by the app's own config (`port: Number(process.env.PORT ?? 8080)`), not by the package |

## Wiring example
```ts
// apps/example-web/playwright.config.ts
import { definePlaywrightConfig } from "@mbround18/playwright-config";

export default definePlaywrightConfig({
  featureAreas: ["smoke", "auth", "api", "wasm"],
  port: Number(process.env.PORT ?? 8080),
  command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist",
  strictPortFlag: false, // example-service has --port/PORT but no --strictPort
  cwd: "../..",          // so the --static-dir path resolves from the repo root
});
// .e2e-env/default.env: BASE_URL=http://localhost:8080, PORT=8080
// pnpm exec playwright test --project smoke
```

## Test adapter
`loadE2eEnv(project, tmpDir, envObject)` writes into the object you pass, so tests never touch `process.env`. For `definePlaywrightConfig`, pass `envDir: tmpDir`, and stub `CI`, `E2E_PROJECT`, `BASE_URL` and `PORT` with `vi.stubEnv(key, undefined)` before each test so that `vi.unstubAllEnvs()` also removes the keys dotenv wrote. Nothing launches a browser or a server at config time.
