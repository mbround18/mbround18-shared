## Purpose
The page for `apps/playground`: pick a starter, edit steps, run them, see each result beside its step. It is not a library. `make playground` builds it and serves `dist/`.

## When not to use
- Do not depend on it. It is `private` and is never published.

## Features
- `src/pipeline.ts` holds the step rules (names, references, what is still missing); `src/starters.ts` the ready-made pipelines; `src/useRun.ts` starts, follows and cancels a run.
- `pnpm --filter @mbround18/playground-web dev` proxies `/api` to `http://127.0.0.1:8090`.

## Environment
- None. The dev server proxies `/api` to `http://127.0.0.1:8090`.

## Wiring example
```ts
// make playground   # builds this page and serves it with the app
// For page work: pnpm --filter @mbround18/playground-web dev
```

## Test adapter
`tests/pipeline.test.ts` covers the step rules and checks every starter is runnable. Run the app with `--sample` for results without a GPU.
