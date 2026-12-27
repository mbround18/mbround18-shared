# Feature Specification: TypeScript packages Node can load

**Feature Branch**: `046-node-loadable-presets` | **Created**: 2026-12-26 | **Status**: Draft

**Input**: ace-auto and shadow-run install `@mbround18/playwright-config` from a git tag, as the guide says, and it fails with `ERR_UNSUPPORTED_NODE_MODULES_TYPE_STRIPPING`: its export is TypeScript, and Node refuses to strip types under `node_modules`. Both copied the code instead.

## User stories

1. **P1.** I install a config package from a tag, import it in `playwright.config.ts` or `vite.config.ts`, and it loads with no extra flag.
2. **P2.** I install `@mbround18/api-client` alone, with no overrides.

## Requirements

- **FR-001** Every package Node itself loads has a JavaScript entry: `playwright-config`, `vite-config`, `wasm-loader` (`./vite`) and `a11y` (helpers and `./reporter`). Packages that only a bundler loads stay as they are.
- **FR-002** TypeScript stays the source and the types consumers see. The JavaScript in `lib/` is generated from it by `make node-js` and committed, because a git install runs no build.
- **FR-003** `make web-check` fails when `lib/` differs from its source.
- **FR-004** `api-client` drops `@mbround18/contracts`, which it never imports.
- **FR-005** CI installs each of these packages from the commit into an empty project with pnpm, and loads it there.

## Success criteria

- **SC-001** In a clean project with the packages under `node_modules`, `playwright test --list` and `vite build` work with their default config loaders.
- **SC-002** `pnpm add` of `api-client` works in a clean project without overrides.

## Limits

- `auth-client`, `capture` and `offline` still depend on other packages here, so they need the overrides in the guide.
