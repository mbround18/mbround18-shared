# Tasks: slam-usa Harvest Follow-ups (typst, SOPS check, telemetry)

**Input**: Design documents from `/specs/018-slam-harvest-followups/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: These are required. FR-002 makes slam's tests the behaviour baseline, and Constitution IV requires TDD. In each story, port the tests first, then the code.

**Source**: a read-only clone of slam-usa from git.boop.ninja (SLAM). Nothing is pushed back to it. All destination paths are relative to the repository root.

## Phase 1: Setup

- [X] T001 Re-clone SLAM read-only (`ssh://git@ssh-git.boop.ninja:2222/Slam-USA/site.git`, BatchMode SSH) into the session scratchpad. Do not keep it in the repo.
- [X] T002 Add `typst`, `typst-pdf`, `typst-layout` and `typst-render`, each pinned `=0.15.1` with `default-features = false`, to `[workspace.dependencies]` in `Cargo.toml`.
- [X] T003 Create a stub `crates/mbr-typst/Cargo.toml` and `src/lib.rs` that depend on the four typst crates, then run `make deny`.
  - If it needs any new advisory, licence or ban exception (SC-006, research R8), STOP and report the failing entries.
  - Do not edit `deny.toml` to make it pass.
  - Outcome, 2026-12-08: quick-xml 0.38 (RUSTSEC-2026-0194 and -0195) comes in through typst's CSL parsing. The owner approved a scoped exception, on the condition that T012 makes `TemplateSet` refuse `.csl` and `.xml` files. The yanked serde 1.0.229 was also bumped to 1.0.230.

## Phase 2: Foundational

- [X] T004 Add the empty test-ledger skeleton `specs/018-slam-harvest-followups/test-ledger.md`, with one section per unit and the same columns as 017 (`slam | new | notes`).

**Checkpoint**: deny passes with typst, so the stories can start.

## Phase 3: User Story 1, document rendering (P1) 🎯 MVP

**Goal**: `mbr-typst` renders a caller's template set, brand and JSON content to a deterministic PDF, page text and optional PNGs, inside a sandbox.

**Independent test**: `cargo test -p mbr-typst`

### Tests first

- [X] T005 [P] [US1] Write an invented fixture template set in `crates/mbr-typst/tests/fixtures/sample/{main.typ,lib.typ,content.json}`, adapted from SLAM's templates.
  - Strip every slam name, colour, logo and block type (FR-004).
  - It reads `/brand.json`, `/content.json` and `/logo.png`, and lays out two pages.
- [X] T006 [P] [US1] Port SLAM `libs/typst/tests/render.rs` (13 tests) to `crates/mbr-typst/tests/render.rs`, rewritten against the new API. Add tests that:
  - page text contains the fixture title;
  - PNG output has one image per page when `png` is set and none otherwise;
  - `max_pages: Some(1)` gives `TooManyPages { limit: 1, got: 2 }`;
  - a syntax error reports its file and 1-based line;
  - a content shape the template cannot use reports the JSON pointer path (`RenderError::Data`).
- [X] T007 [P] [US1] Write `crates/mbr-typst/tests/sandbox.rs`. Each of these fails with a typed error, and no system font is ever loaded:
  - `#import "@preview/x:0.1.0"`;
  - `read("/etc/hostname")`;
  - an unknown virtual path;
  - an undecodable logo, which gives `Asset { path: "/logo.png" }`;
  - a `TemplateSet` with a `.csl` or `.xml` file, which `TemplateSet::new` refuses (the guard behind the quick-xml exception in `deny.toml`).
- [X] T008 [P] [US1] Write `crates/mbr-typst/tests/determinism.rs`:
  - 10 renders with the same `Options::at(ts)` give one distinct sha256 (SC-003);
  - a different timestamp gives a different hash;
  - a template with `while true {}` and `timeout: Some(2s)` returns `Timeout` or typst's loop-limit `Template` error within 3 s.
- [X] T009 [P] [US1] Write `crates/mbr-typst/tests/fonts.rs`: every file in `crates/mbr-typst/fonts/` is a `.ttf` listed in `fonts/OFL.txt`, and rendering with `Brand { fonts: vec![] }` succeeds (FR-013).

### Implementation

- [X] T010 [US1] Add Inter Regular and Inter Bold (SIL OFL 1.1, from the upstream rsms/inter release) and their `OFL.txt` to `crates/mbr-typst/fonts/`.
  - Do not use the `typst-assets` fonts (DejaVu is not OFL, R7).
  - Do not use slam's Fredoka or DotGothic16.
- [X] T011 [US1] Implement `RenderError` in `crates/mbr-typst/src/error.rs`, `#[non_exhaustive]`, with the variants `Template { file, line, message }`, `Data { path, message }`, `Font { family }`, `Asset { path }`, `TooManyPages { limit, got }`, `Timeout { limit }` and `UnknownDocument`. `Display` never contains content values.
- [X] T012 [P] [US1] Implement `TemplateSet::new` in `crates/mbr-typst/src/templates.rs`, porting SLAM `templates.rs`. Paths are absolute virtual paths, and each entry must be a key of `files`. Refuse any `.csl` or `.xml` path; this guard is what the quick-xml advisory exception in `deny.toml` depends on.
- [X] T013 [P] [US1] Implement `Brand`, `Logo`, `LogoFormat`, `FontFamily` and `Color` in `crates/mbr-typst/src/brand.rs`.
  - A palette key is `[a-z0-9-]+` and a colour is `#rrggbb`.
  - `Brand` serialises to the `/brand.json` shape in contracts/mbr-typst.md.
- [X] T014 [US1] Port SLAM `world.rs` to `crates/mbr-typst/src/world.rs`:
  - It serves only the template files, `/brand.json`, `/content.json` and `/logo.<ext>`.
  - `refuse()` answers packages with `PackageError::NotFound` and every other path with `FileError::NotFound`.
  - The fonts are the bundled ones, then the brand's.
  - `today` comes from `Options.timestamp`.
- [X] T015 [US1] Implement `Options`, `PngOptions`, `Rendered` and `render_pdf` in `crates/mbr-typst/src/lib.rs`, porting SLAM `render_pdf_with_assets` and `render_png_pages`.
  - `ident` and `timestamp` come from the options.
  - The page cap is checked after layout. The time cap runs compilation on a worker thread (R3).
  - `pixel_per_pt` must be in `0.25..=8.0`.
  - Emit a `typst.render` span with `document`, `templates.version`, `pages`, `duration_ms` and `outcome`.
  - Map typst diagnostics to `Template { file, line }`.
- [X] T016 [US1] Write `crates/mbr-typst/{README.md,llms.md}` with a doctest that renders an inline one-page template. Write `docs/guides/typst.md`, add the README catalogue row, and fill the mbr-typst section of `test-ledger.md`.

**Checkpoint**: `cargo test -p mbr-typst` and `cargo clippy -p mbr-typst --all-targets -- -D warnings` pass. Commit, naming SLAM `libs/typst` (SC-006 of 017).

## Phase 4: User Story 2, SOPS check (P1)

**Goal**: `@mbround18/k8s-sops-check` enforces rules 1–8 over a Kubernetes tree, with exit codes 0, 1 and 2, and `templates/k8s` runs it in CI.

**Independent test**: `pnpm --filter @mbround18/k8s-sops-check test && make k8s-check`

### Tests first

- [X] T017 [US2] Create `packages/k8s-sops-check/{package.json,tsconfig.json,vitest.config.ts}`, mirroring `packages/a11y`.
  - `"bin": { "k8s-sops-check": "./src/cli.js" }`, `"engines": { "node": ">=24" }`, no runtime dependencies, and the scripts `check`, `lint` and `test`.
- [X] T018 [P] [US2] Port SLAM `scripts/k8s-sops-check.test.ts` (34 tests) to `packages/k8s-sops-check/src/check.test.ts` and `src/render.test.ts`, converting from `node:test` to Vitest. Add tests for:
  - a `*.example` file under `secrets/`, which is exempt from rules 1–3 but still fails rule 5 if it is a Secret manifest;
  - `--protected-kinds` and `--prune-marker` overriding the defaults;
  - a marker value (`PLANTED-7f3a`) planted in every fixture, which never appears in any finding message (SC-004).
- [X] T019 [P] [US2] Write `packages/k8s-sops-check/src/cli.test.ts`. It spawns `node src/cli.js` on temp-dir trees and checks:
  - exit 0 with the summary line on stdout;
  - exit 1 with `k8s-sops-check: rule N: FILE: ...` on stderr;
  - exit 2 for an unknown flag, a missing `--root` value and a bad `--render` usage;
  - the planted marker is absent from stdout and stderr.

### Implementation

- [X] T020 [US2] Port the rules 1–6 logic (the dotenv, JSON and YAML-lite parsers, `checkSopsFile`, `checkSecretYaml`, `checkKustomization`, `checkFiles`) from SLAM `scripts/k8s-sops-check.ts` to `packages/k8s-sops-check/src/check.ts`.
  - Export `checkFiles(root, files, opts?)`, `CheckOptions`, `Finding`, `DEFAULT_PROTECTED_KINDS` and `DEFAULT_PRUNE_MARKER`.
  - Add the `.example` exemption (R5).
  - Remove slam path and spec references.
- [X] T021 [US2] Port `renderedObjects` and `checkRender` (rules 7–8) to `packages/k8s-sops-check/src/render.ts`, with configurable protected kinds and prune marker (FR-025).
- [X] T022 [US2] Write `packages/k8s-sops-check/src/cli.js`: a `#!/usr/bin/env node` shebang, argument parsing for `--root`, `--render`, `--no-namespace`, `--protected-kinds` and `--prune-marker`, a `report()` function, and exit codes 0, 1 and 2 (FR-022).
- [X] T023 [US2] Add `templates/k8s/.sops.yaml` with a documented example age recipient. Make sure `templates/k8s/secrets/__APP__.sops.env.example` holds placeholders only.
- [X] T024 [US2] Wire `Makefile` `k8s-check`:
  - Before rendering, run `node packages/k8s-sops-check/src/cli.js --root $(K8S_DIR) $$(git ls-files -co --exclude-standard $(K8S_DIR) | sed 's#^$(K8S_DIR)/##')`.
  - After rendering, run `node packages/k8s-sops-check/src/cli.js --render example target/k8s-check.rendered.yaml`.
  - Check that `make k8s-check` passes on the template as shipped (SC-007).
- [X] T025 [US2] Write `packages/k8s-sops-check/{README.md,llms.md}`. Write `docs/guides/k8s-sops-check.md`, covering the git-path install, a CI step, a pre-commit hook entry and the rules table. Add the README package row and fill the SOPS section of `test-ledger.md`.

**Checkpoint**: the package tests, `check` and `lint` pass, and `make k8s-check` passes. Commit, naming SLAM `scripts/k8s-sops-check.ts`.

## Phase 5: User Story 3, consent-aware telemetry (P2)

**Goal**: `@mbround18/web-telemetry` gains a definition allowlist, per-category consent, scrubbing, a bounded batching buffer and a selectable logs or traces signal, while every existing export stays frozen.

**Independent test**: `pnpm --filter @mbround18/web-telemetry test && pnpm --filter @mbround18/web-telemetry check`

### Tests first

- [X] T026 [US3] Record a baseline: run `pnpm --filter @mbround18/web-telemetry test` and note the pass count of `src/{index,browser,faro}.test.ts` (24 tests) in `test-ledger.md`. These files MUST NOT be edited (FR-030).
- [X] T027 [P] [US3] Copy SLAM `packages/telemetry/test/scrub-vectors.json` verbatim to `packages/web-telemetry/src/scrub-vectors.json`. Port `scrub.test.ts` (4) to `packages/web-telemetry/src/scrub.test.ts`.
- [X] T028 [P] [US3] Port `definition.test.ts` (17) to `packages/web-telemetry/src/definition.test.ts`, against an invented fixture definition in `src/fixtures/definition.ts`. Tests that asserted slam's real `definition.json` contents are rewritten against the fixture or dropped, with the reason in the ledger.
- [X] T029 [P] [US3] Port `consent.test.ts` (39) to `packages/web-telemetry/src/consent.test.ts`. Add tests for:
  - `optedOut` mapping to no optional categories;
  - a caller-chosen `storagePrefix`;
  - a choice made under an older list version being re-asked;
  - GPC or DNT keeping optional categories off until the visitor chooses (FR-032).
- [X] T030 [P] [US3] Port `core.test.ts` (40) to `packages/web-telemetry/src/core.test.ts`. Add tests for:
  - the default signal producing `resourceLogs` and `signal: "traces"` producing `resourceSpans`;
  - a record outside the definition, or in an ungranted category, never reaching the fake transport;
  - the 500-record capacity dropping the oldest;
  - flushes at 50 records, at 10 s on the fake timer, and on `pageHidden()`;
  - the transport closing on 404, 429 and a network error (FR-034, FR-035, FR-037).
- [X] T031 [P] [US3] Port `browser.test.ts` (8) to `packages/web-telemetry/src/adapters/browser.test.ts`.

### Implementation

- [X] T032 [P] [US3] Port `types.ts`, `ids.ts`, `records.ts` and `routes.ts` to `packages/web-telemetry/src/`.
  - `ATTRIBUTE_KEYS` and `SPAN_NAMES` become caller-defined, carried by the `Definition`, and are no longer slam constants.
- [X] T033 [P] [US3] Port `definition.ts` to `packages/web-telemetry/src/definition.ts`, with `Definition`, `Category`, `DataPoint` and `checkDefinition(def): string[]`. Do NOT ship slam's `definition.json`.
- [X] T034 [P] [US3] Port `scrub.ts` to `packages/web-telemetry/src/scrub.ts`, exporting `scrubText` and `scrubUrl(u, routes?)`.
- [X] T035 [US3] Port `consent.ts` to `packages/web-telemetry/src/consent.ts`, exporting `readConsent`, `saveConsent`, `defaultGranted` and `allowed`. The storage key is `${storagePrefix}consent`, and the opted-out mapping follows R6.
- [X] T036 [US3] Port `buffer.ts` and `encode.ts` to `packages/web-telemetry/src/`.
  - `encode` dispatches on `signal`.
  - `"logs"` builds `resourceLogs` with the same record shape as the existing `otlpLogs`.
  - `"traces"` is slam's span encoder.
- [X] T037 [US3] Port `core.ts` to `packages/web-telemetry/src/core.ts`, exporting `createTelemetry(ports, options)`.
  - The defaults are `signal: "logs"`, `capacity: 500`, `batch: 50` and `flushMs: 10_000`.
  - Slam's relay and route specifics are removed.
- [X] T038 [US3] Port `adapters/browser.ts` to `packages/web-telemetry/src/adapters/browser.ts`, exporting `browserPorts({ endpoint })` and `reportVitals(t, load?)`. `web-vitals` is loaded only through dynamic `import()`.
- [X] T039 [US3] Update `packages/web-telemetry/package.json`:
  - Add the exports `./definition`, `./consent`, `./scrub`, `./core` and `./adapters/browser`.
  - Add `web-vitals` ^6 as an optional peer dependency (`peerDependenciesMeta`) and as a dev dependency.
  - Leave the existing `.`, `./browser` and `./faro` entries byte-for-byte unchanged.
  - Then run `pnpm install` and commit the `pnpm-lock.yaml` change.
- [X] T040 [US3] Extend `docs/guides/web-telemetry.md` with the consent, definition and signal sections and a migration note ("nothing to change; opt-in"). Update `packages/web-telemetry/{README.md,llms.md}` and the catalogue row, and fill the telemetry section of `test-ledger.md`.
- [ ] T041 [US3] SC-002: point a scratch copy of shadow-run's `@mbround18/web-telemetry` dependency at this branch's commit, and run its build and telemetry tests with no code changes. Record the result in `test-ledger.md`. Do not commit to shadow-run.

**Checkpoint**: all web-telemetry tests pass, including the 25 untouched baseline tests. Commit, naming SLAM `packages/telemetry`.

## Phase 6: Polish

- [ ] T042 Run the FR-001 grep from quickstart.md §5. It must print nothing.
- [ ] T043 Run `make llms` and commit the regenerated `llms.txt` and `llms-full.txt`.
- [ ] T044 Add a CHANGELOG entry under Unreleased for `mbr-typst`, `@mbround18/k8s-sops-check` and the web-telemetry additions.
- [ ] T045 Run the batch gate once: `make check`, `make web-check` and `make k8s-check`. Check that `test-ledger.md` accounts for every slam test (SC-001).

## Dependencies

- T002 and T003 (the deny gate) block US1. US2 and US3 do not depend on typst, so they can start after T001.
- The stories are independent of one another. Each touches only its own crate or package, its guide and its catalogue row.
- The files that must be serialized are `Cargo.toml`, `Cargo.lock`, `pnpm-lock.yaml`, `README.md` (the catalogue), `Makefile`, `test-ledger.md` and `llms*.txt`.
- Within a story, the tests (marked [P]) come before the implementation. T012 and T013 can run together, and so can T032, T033 and T034.

## Parallel example

```text
Worker A: US1  T005–T016   (crates/mbr-typst)
Worker B: US2  T017–T025   (packages/k8s-sops-check, Makefile k8s-check)
Worker C: US3  T026–T041   (packages/web-telemetry)
Main session: T001–T004, the ledger merges, and Polish T042–T045
```

## Implementation strategy

1. MVP: US1 (`mbr-typst`), behind the deny gate.
2. US2 next, because it is also P1 and is the smallest piece.
3. US3 last, because it carries the most risk to an existing user and is gated by T041.
4. Each story lands as its own signed commit series naming its slam source. Run the batch gate once, at the end, then push.
