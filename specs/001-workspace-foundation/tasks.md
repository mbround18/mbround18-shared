# Tasks: Workspace Foundation

**Input**: Design documents from `/specs/001-workspace-foundation/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/

**Tests**: Requested by the spec (TDD for xtask; CI as the integration test).

## Format: `[ID] [P?] [Story] Description`

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Create root `Cargo.toml` workspace (`resolver = "3"`, members `apps/*` `crates/*`, `[workspace.package]` edition 2024 / rust-version 1.99.1 / license / repository, `[workspace.dependencies]` seed: clap, anyhow, thiserror, serde, serde_json, tokio, tracing; `[workspace.lints]` per research R5; `[profile.release]` and `[profile.wasm-release]` per spec FR-006)
- [x] T002 [P] Create `rust-toolchain.toml` (R4), `rustfmt.toml`, `clippy.toml` (R5), `deny.toml` (R6)
- [x] T003 [P] Create `crates/.gitkeep`, `packages/.gitkeep`, `docs/guides/.gitkeep`
- [x] T004 [P] Create `LICENSE-MIT` and `LICENSE-APACHE` (assumed `MIT OR Apache-2.0`; swap if the user answers FR-016 differently)
- [x] T005 [P] Create `package.json` (packageManager pnpm@10, scripts check/lint/test via `pnpm -r`), `pnpm-workspace.yaml` (`packages/*`), `tsconfig.base.json` (R9), `.npmrc` (`engine-strict`, `auto-install-peers`)

## Phase 2: Foundational (Blocking Prerequisites)

- [x] T006 Create `apps/example-service/Cargo.toml` (workspace-inherited fields, `lints.workspace = true`) and `src/main.rs` printing `"{CARGO_PKG_NAME} {CARGO_PKG_VERSION}"`; `cargo build` succeeds with zero warnings
- [x] T007 Create `Makefile` implementing `contracts/makefile-targets.md` including the `gc` target (R11) and `build: gc`
- [x] T008 Generate `Cargo.lock`; run `make fmt-check lint test deny` locally and fix anything that fails

**Checkpoint**: workspace compiles, lint/deny gates green.

## Phase 3: User Story 1 - Contributor builds and tests (P1)

- [x] T009 [US1] Write `.github/workflows/ci.yml` per `contracts/ci-jobs.md` with SHA-pinned actions (resolve SHAs with `gh api repos/<owner>/<repo>/git/ref/tags/<tag>`); include `concurrency` and `permissions`
- [x] T010 [P] [US1] Write `renovate.json` (`config:recommended`, `helpers:pinGitHubActionDigests`, group rust + pnpm minor/patch, `rangeStrategy: bump`)
- [x] T011 [US1] Add a unit test in `apps/example-service` that fails on `unwrap()` outside tests? No: instead add `apps/xtask/tests/lint_policy.rs`-style doc in CONTRIBUTING; verify manually that an `unsafe {}` block fails `make lint` (record in PR description) and remove it

## Phase 4: User Story 2 - Adopter discovers via llms.txt (P1)

- [x] T012 [US2] Create `apps/xtask/Cargo.toml` (`publish = false`, deps cargo_metadata, clap, anyhow, pulldown-cmark, similar) and `src/main.rs` with `llms [--check] [--root PATH]`
- [x] T013 [P] [US2] Write failing tests `apps/xtask/tests/llms.rs` against `tests/fixture_workspace/` (two crates, one `publish=false`, one package; cases: renders index in sorted order; missing fragment errors; misordered heading errors; `--check` detects drift; output is byte-stable across two runs)
- [x] T014 [US2] Implement `apps/xtask/src/fragment.rs` (parse + validate per `contracts/llms-fragment.md`)
- [x] T015 [US2] Implement `apps/xtask/src/llms.rs` (member discovery via `cargo_metadata` + `packages/*/package.json`, rendering per data-model.md, `--check` diff with `similar`)
- [x] T016 [US2] Write `apps/example-service/llms.md` (worked example with all six sections) and `apps/xtask/llms.md`
- [x] T017 [US2] Run `make llms`; commit `llms.txt` and `llms-full.txt`; `make llms-check` passes; add `llms` job to CI
- [x] T018 [P] [US2] Write `docs/guides/adopting-a-crate.md` (git dep pinned to tag, feature flags, in-memory adapter for tests, upgrade via CHANGELOG)

## Phase 5: User Story 3 - Hygiene (P2)

- [x] T019 [US3] Verify `make gc` with cargo-sweep absent (prints note, exit 0) and with Docker stopped (prints note, exit 0); document `GC_DAYS` / `GC_DOCKER_KEEP` in CONTRIBUTING
- [x] T020 [US3] Run `cargo sweep --time 14 --dry-run` once on this checkout and record the result in the PR description (global rule: preview before first real run)

## Phase 6: User Story 4 - Container and CI templates (P2)

- [x] T021 [US4] Write `templates/Dockerfile` per R10 and build it for `example-service`; verify uid 65532 (`docker inspect`), no `/bin/sh`, second build reuses the cook layer
- [x] T022 [P] [US4] Write `templates/ci.yml` (identical jobs, `BIN` placeholder) and `templates/README.md`; add `templates-check` step to CI that diffs `templates/ci.yml` against `.github/workflows/ci.yml` modulo the placeholder line
- [x] T023 [US4] Add `docker` Makefile target and `docker` CI job

## Phase 7: User Story 5 - pnpm workspace (P3)

- [x] T024 [US5] Add a placeholder `packages/.gitkeep` only (real packages arrive in 012); ensure `pnpm install` with an empty workspace produces a lockfile and `pnpm -r check` exits 0
- [x] T025 [US5] Add `web` CI job (`pnpm/action-setup` reads `packageManager`; `actions/setup-node` with pnpm cache)

## Phase 8: Polish & Cross-Cutting

- [x] T026 [P] Write `README.md` (what this is, how to adopt, link llms.txt), `CONTRIBUTING.md` (setup, layout, lint policy, adding a crate checklist, llms fragments, release = tag + CHANGELOG), `CHANGELOG.md` (Keep a Changelog, Unreleased)
- [x] T027 Update `.gitignore` for `pnpm` artefacts (`.pnpm-store`, `*.tsbuildinfo`)
- [x] T028 Run full `make check` and `make web-check`; confirm CI green on the PR
- [x] T029 Update `.specify/memory/constitution.md` only if a decision here contradicts it (expected: none)

## Dependencies & Execution Order

- Phase 1 → Phase 2 → (Phase 3 ∥ Phase 4 ∥ Phase 6) → Phase 5, 7 → Phase 8.
- T013 (tests) before T014/T015 (TDD).
- T017 depends on T014–T016. T022 depends on T009.

## Implementation Strategy

MVP = Phases 1–4 (workspace compiles, CI green, `llms.txt` generated and checked). Phases 5–7 are small and can land in the same PR or the next. Commit after each phase at minimum.

## Completion notes (2026-11-05)

- T011: an `unsafe {}` block in `example-service` fails `make lint` with `usage of an unsafe block` (forbidden by `unsafe_code = "forbid"`); reverted.
- T020: `cargo sweep --time 14 --dry-run` on a fresh checkout: nothing to clean.
- T021: image 43 MB, `User=65532:65532`, `/bin/sh` absent, cook layer `CACHED` on rebuild. Dockerfile touches `crates/.gitkeep` before cooking because the chef skeleton drops it and an empty `crates/*` glob fails manifest loading.
- T029: constitution unchanged. Added `clippy::redundant_pub_crate = allow` to workspace lints (conflicts with rustc `unreachable_pub`), recorded in CONTRIBUTING.
- Deviations from plan: pnpm 12 / Node 26 are installed locally, so `packageManager` pins pnpm@12.4.2 and CI uses Node 24 (`engines.node >= 24`). `apps/xtask/llms.md` not written (publish = false members are excluded; `example-service/llms.md` is the worked example).
