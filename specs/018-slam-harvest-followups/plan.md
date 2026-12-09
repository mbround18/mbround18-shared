# Implementation Plan: slam-usa Harvest Follow-ups (typst, SOPS check, telemetry)

**Branch**: `018-slam-harvest-followups` | **Date**: 2026-12-08 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/018-slam-harvest-followups/spec.md`

## Summary

Port the three slam-usa pieces left out of 017. Each one lands as its own commit series.

| Unit | From (slam-usa) | Shape |
|---|---|---|
| `mbr-typst` | `libs/typst` (lib, world, templates) | A Rust crate. It renders a caller's template set with a caller's `Brand` and JSON content to PDF, page text and optional PNGs, inside a sandboxed in-memory `World`. Inter (OFL) is bundled. |
| `@mbround18/k8s-sops-check` | `scripts/k8s-sops-check.ts` and its test | A package with a `k8s-sops-check` bin and no runtime dependencies, in JS with JSDoc types so it runs on Node ≥24 from `node_modules` with no build step (research R4). Rules 1–8 and render mode stay. The protected kinds and the prune marker become configurable. |
| `@mbround18/web-telemetry` (extended) | `packages/telemetry` | New subpath exports `./definition`, `./consent`, `./scrub`, `./core` and `./adapters/browser`. The existing `.`, `./browser` and `./faro` exports are unchanged. The core can encode OTLP logs (the default) or OTLP traces. |

The porting rules are the same as 017:
- Copy the source.
- Replace slam names and spec references.
- Adopt the workspace lints and `thiserror` errors.
- Write docs: `llms.md`, `README.md`, the catalogue row and a guide.
- Bring slam's tests over as the baseline, with a ledger.

## Technical Context

**Language/Version**:
- Rust edition 2024, toolchain 1.99.1 (pinned).
- TypeScript 5.9, ESM, Node ≥24.

**Primary Dependencies**, by unit. **new** marks a dependency not yet in the workspace.
- `mbr-typst`:
  - `typst`, `typst-pdf`, `typst-layout` and `typst-render`, all `=0.15.1` (**new**). Pinned exactly, as slam did, because typst's API changes between minors.
  - `serde_json`, `sha2`, `thiserror`, `jiff`. jiff replaces slam's chrono for the fixed timestamp.
- `@mbround18/k8s-sops-check`: none at runtime, only `node:fs`, `node:path` and `node:url`. Dev dependency: `vitest`.
- `@mbround18/web-telemetry`: `web-vitals` ^6 (**new**). It is an optional peer dependency, loaded only by `./adapters/browser` through a dynamic import, so current users install nothing new.

**Storage**: none. Consent lives in the browser's storage through an injected port, under a key prefix the caller chooses.

**Testing**:
- `cargo test -p mbr-typst`, offline. It uses an invented fixture template set (`tests/fixtures/sample/`) and checks that the PDF hash is identical across 10 renders.
- Vitest for the SOPS check. The fixture trees are written to a temp dir in each test, and a marker value is planted in each one (SC-004).
- Vitest for telemetry. slam's `node --test` files become Vitest, `scrub-vectors.json` comes over verbatim, and the existing tests run unchanged.

**Target Platform**:
- Linux servers for `mbr-typst`.
- Node ≥24 in CI and pre-commit for the check.
- Browsers for telemetry; the core also runs in Node with no browser.

**Project Type**: libraries and one CLI package.

**Performance Goals**:
- The fixture document renders in under 1 s in a release build.
- The SOPS check runs in time linear in the number and size of files.

**Constraints**:
- No new advisory, licence or ban exceptions (SC-006). typst's dependency tree must pass `make deny` before any code lands.
- Bundled fonts must be OFL only.
- No network access and no host filesystem access from templates.

**Scale/Scope**:
- About 720 Rust lines.
- About 720 TS lines for the check and its tests.
- About 1,350 TS lines for telemetry.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-typst` is the adapter to typst itself, the same shape as `mbr-ffmpeg`. Its inputs (`TemplateSet`, `Brand`, `serde_json::Value`) are plain data, with no slam or proto types. In telemetry, every browser touchpoint is a `Ports` field (FR-036), and `adapters/browser` is the only file that touches `window`. The SOPS check is a pure function over (path, text) pairs, with a thin CLI shell around it. |
| II. One line, one file | PASS | Each unit gets `llms.md`, a README, a catalogue row and a guide (`docs/guides/typst.md`, `k8s-sops-check.md`, and an extended `web-telemetry.md`). `render_pdf(&templates, &brand, "sample", &content, &Options::default())` works with defaults. |
| III. Strict lints | PASS | `forbid(unsafe_code)`, workspace lints and a `#[non_exhaustive] RenderError`. There are no secrets in these units. |
| IV. Deterministic tests | PASS | The PDF timestamp and ident are inputs, `World::today` returns the caller's date, and the fonts are fixed. Telemetry uses injected clock, random, timer and storage ports. The check is pure; its I/O happens only in the CLI shell. |
| V. Observability | PASS | `mbr-typst` emits a `typst.render` span with the template, page count, `duration_ms` and outcome, never content. The telemetry package *is* observability. The check is a CI tool with no spans. |
| Workspace layout | NOTE | The check is a TS package with a `bin`, not a Rust binary in `apps/`. See research R4. |

## Project Structure

### Documentation (this feature)

```text
specs/018-slam-harvest-followups/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── mbr-typst.md
│   ├── k8s-sops-check.md
│   └── web-telemetry.md
└── tasks.md            (/speckit-tasks)
```

### Source Code (repository root)

```text
crates/mbr-typst/
├── src/{lib,world,templates,brand,error}.rs
├── fonts/Inter-{Regular,Bold}.ttf  fonts/OFL.txt
└── tests/{render,sandbox,determinism}.rs  tests/fixtures/sample/{main.typ,lib.typ,content.json}
packages/k8s-sops-check/
├── src/{check,render,cli}.js   bin: k8s-sops-check -> src/cli.js   (JS + JSDoc types; see research R4)
└── src/{check,render,cli}.test.ts  src/test-fixtures.ts
packages/web-telemetry/
├── src/{index,browser,faro}.ts                                   (unchanged)
├── src/{definition,consent,scrub,core,buffer,encode,ids,records,routes,types}.ts   (new)
├── src/adapters/browser.ts                                       (new)
└── src/{definition,consent,core,scrub,adapters/browser}.test.ts  src/scrub-vectors.json   (tests sit beside the code, as the package already does)
docs/guides/
├── typst.md  k8s-sops-check.md  web-telemetry.md (extended)
templates/k8s/.sops.yaml                                          (new: example recipient set for rule 4)
Makefile: k8s-check runs the SOPS check before rendering, and render mode on target/k8s-check.rendered.yaml
```

**Structure Decision**:
- One new crate and one new package. The existing `web-telemetry` package grows by new subpaths only.
- `Makefile` `k8s-check` gains two lines, which makes SC-007 true in CI with no new job.

## Complexity Tracking

| Departure | Why needed | Simpler alternative rejected because |
|---|---|---|
| The SOPS check ships as a Node package with a `bin`, not a Rust binary in `apps/`, and is written in `.js` with JSDoc types rather than `.ts` | Consuming repos already have Node ≥24 and pnpm, and install shared TS packages by git path (`github:mbround18/mbround18-shared#<tag>&path:packages/...`). Plain JS with JSDoc runs as it is, so there is no build step; `.ts` is ruled out because Node refuses to strip types under `node_modules`, where the installed bin lives, and `checkJs` keeps the type checking. Porting 336 lines to Rust would mean shipping per-platform binaries or making every consumer run `cargo install`. | A Rust binary needs a release-asset pipeline or a toolchain in every consuming CI, and the tests would have to be rewritten instead of carried over. |
| `typst*` pinned with `=0.15.1` | typst breaks its `World` and layout API between minor versions, and the output bytes (FR-011) depend on the exact version. | Caret ranges would let a lockfile refresh change PDF bytes and break determinism tests. Renovate still raises bumps as PRs. |
