# Implementation Plan: Workspace Foundation

**Branch**: `001-workspace-foundation` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/001-workspace-foundation/spec.md`

## Summary

Stand up the mbround18-shared monorepo skeleton: a Cargo workspace (edition 2024, Rust 1.99.1 pinned) with inherited lints, deny and fmt policy, a pnpm workspace for `packages/*`, a self-documenting Makefile whose `build` depends on `gc`, GitHub Actions CI with SHA-pinned actions, a cargo-chef distroless Dockerfile template, and an `xtask` binary that generates `llms.txt` / `llms-full.txt` from workspace metadata plus per-crate `llms.md` fragments, with a drift check in CI. A placeholder `apps/example-service` exercises the Dockerfile and CI and becomes the reference wiring for features 002–010.

## Technical Context

**Language/Version**: Rust 1.99.1 (edition 2024) via `rust-toolchain.toml`; Node 24 LTS + pnpm 10 for `packages/*`

**Primary Dependencies**: Rust side has none at runtime in this feature. `xtask` uses `cargo_metadata`, `clap`, `anyhow`, `pulldown-cmark` (fragment section validation). Tooling: `cargo-deny`, `cargo-sweep` (optional), `cargo-chef` (Docker only), `wasm32-unknown-unknown` target.

**Storage**: N/A

**Testing**: `cargo test --workspace --locked`; `xtask` unit tests on a fixture workspace; `make llms-check` as the drift test; `pnpm -r check` (tsc) and `pnpm -r test` (vitest) for packages; CI is the end-to-end test.

**Target Platform**: Linux x86_64 (dev + CI), container runtime `gcr.io/distroless/cc-debian13:nonroot`; wasm32 target installed for later features.

**Project Type**: Monorepo of library crates (`crates/*`) with thin binaries (`apps/*`) and TS packages (`packages/*`).

**Performance Goals**: Warm-cache CI Rust gates < 10 min at feature 012 (SC-002); `make llms` < 2 s.

**Constraints**: Zero warnings policy (`-D warnings` in CI); no `unsafe`; hygiene never fails a build; no network in `xtask`.

**Scale/Scope**: ~25 crates and ~7 packages by feature 012; this feature creates 2 crates-worth of code (`xtask`, `example-service`) and ~15 config files.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS (n/a) | No domain code here; `xtask` is a dev tool under `apps/`, exempt from the `mbr-` prefix per constitution layout. |
| II. Adoptable in one line | PASS | Delivers `llms.txt`, `llms-full.txt`, fragment contract, drift check, CHANGELOG seed. |
| III. Modern Rust, strictly linted | PASS | Toolchain pin, workspace lints, clippy.toml, deny.toml, rustfmt.toml all defined here. |
| IV. Test-first & deterministic | PASS | `xtask` tested against a fixture workspace; generator output is a pure function of inputs (stable ordering, no timestamps). |
| V. Observability & operability | PASS (n/a) | Example service only prints version; probes arrive in 003/005. |
| Workspace layout | PASS | `crates/`, `apps/`, `packages/`, `docs/guides/`, `templates/`. |

Post-design re-check: no violations. Complexity Tracking left empty.

## Phase 0: Research

See [research.md](research.md). Decisions: `xtask` pattern over a build script or external tool for `llms.txt`; `pulldown-cmark` heading scan for fragment validation; `MIT OR Apache-2.0` assumed pending user answer; Node 24 / pnpm 10; action SHAs resolved at implementation time and pinned by renovate afterwards.

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `WorkspaceMember`, `LlmsFragment` (six required sections), `LlmsIndex` rendering rules.

### Contracts

- [contracts/makefile-targets.md](contracts/makefile-targets.md): target names, behaviour and exit codes other repos may rely on.
- [contracts/llms-fragment.md](contracts/llms-fragment.md): the `llms.md` fragment format and the generated `llms.txt` layout.
- [contracts/ci-jobs.md](contracts/ci-jobs.md): job names and commands, so templates and this repo stay identical.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/001-workspace-foundation/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── makefile-targets.md
│   ├── llms-fragment.md
│   └── ci-jobs.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                 # [workspace] resolver=3, members, package/deps/lints, profiles
Cargo.lock
rust-toolchain.toml        # 1.99.1, rustfmt, clippy, wasm32-unknown-unknown
rustfmt.toml
clippy.toml                # allow-unwrap-in-tests, allow-expect-in-tests
deny.toml
Makefile
renovate.json
package.json               # packageManager pnpm@10.x, scripts check/lint/test
pnpm-workspace.yaml        # packages/*
pnpm-lock.yaml
tsconfig.base.json
llms.txt                   # generated
llms-full.txt              # generated
LICENSE-MIT / LICENSE-APACHE (pending FR-016 answer)
README.md
CONTRIBUTING.md
CHANGELOG.md
.github/workflows/ci.yml
.github/dependabot.yml     # none; renovate.json instead
apps/
├── xtask/
│   ├── Cargo.toml         # publish = false
│   ├── llms.md            # not required (publish=false) but present as a worked example
│   ├── src/main.rs        # clap: `llms [--check]`
│   ├── src/llms.rs        # discovery + rendering
│   ├── src/fragment.rs    # llms.md parsing + validation
│   └── tests/fixture_workspace/   # tiny workspace used by tests
└── example-service/
    ├── Cargo.toml
    ├── llms.md
    └── src/main.rs        # prints name + version; grows across 002–010
crates/                    # empty in this feature (.gitkeep)
packages/                  # empty in this feature (.gitkeep)
templates/
├── Dockerfile
├── ci.yml
└── README.md              # how to copy + placeholders
docs/
├── guides/
│   └── adopting-a-crate.md
└── research/              # already present
```

**Structure Decision**: Single Cargo workspace plus a pnpm workspace at the same root. Dev tooling is a binary under `apps/xtask` invoked via Makefile (`cargo run -p xtask -- llms`), keeping the Makefile thin and the logic testable.

## Complexity Tracking

None.
