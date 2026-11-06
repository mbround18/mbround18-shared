# @mbround18/playwright-config

One call sets up Playwright for an app. You get one project per feature area, so each area runs
on its own. Env files are chosen per target, and the config always starts its own server.

## Use

```ts
// playwright.config.ts
import { definePlaywrightConfig } from "@mbround18/playwright-config";

export default definePlaywrightConfig({
  featureAreas: ["smoke", "auth", "api"],
  port: Number(process.env.PORT ?? 4173),
  command: "pnpm exec vite preview",          // runs as "pnpm exec vite preview --strictPort --port 4173"
});
```

For a server that has no `--strictPort` flag, such as the Rust example service, set
`strictPortFlag: false`. That server fails on a busy port anyway. Use `cwd` if the command has
to run from another directory:

```ts
definePlaywrightConfig({
  featureAreas: ["smoke"],
  port: 8080,
  command: "cargo run -q -p example-service -- --static-dir apps/example-web/dist",
  strictPortFlag: false,
  cwd: "../..",
});
```

`reuseExistingServer` is always `false`. If something already listens on the port, the run fails.
It never tests a build of unknown origin.

## Layout

```
tests/e2e/
  smoke/*.spec.ts
  auth/*.spec.ts
  api/*.spec.ts
```

- Run one area with `pnpm exec playwright test --project auth`.
- Tag a test `@serial` (`test("migrates @serial", …)`) and it moves to the `serial` project. That
  project runs with one worker, after every feature project has finished.
- `browsers: ["chromium", "firefox"]` names the projects `auth-chromium`, `auth-firefox` and so on.
- `gpu: "angle"` gives Chromium software WebGL (SwiftShader) in headless CI.

## Environments

Before the config is built, `.e2e-env/${E2E_PROJECT ?? "default"}.env` is loaded. Variables
already set in the environment win over the file.

- `E2E_PROJECT=staging pnpm exec playwright test` loads `.e2e-env/staging.env`. If that file is
  missing, the run fails.
- With `E2E_PROJECT` unset, `.e2e-env/default.env` is loaded if it exists.
- `baseURL` is the `baseURL` option if you pass one. Otherwise it is `BASE_URL`, then
  `http://localhost:<port>`. It is read after the file loads.
- `E2E_PROJECT` must be a plain file name: letters, digits, `.`, `_` and `-`.

CI (`CI` set) turns on `forbidOnly`, one retry, and the `github` and `html` reporters.
