# Feature Specification: Workspace Foundation

**Feature Branch**: `001-workspace-foundation`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "Cargo + pnpm workspace skeleton, toolchain, lints, deny, Makefile gc, CI, Dockerfile template, llms.txt generator, docs layout"

**Research**: `docs/research/04-k8s-deploy-ci-meta-patterns.md` §3–4, `docs/research/05-mcp-ts-contracts-patterns.md` §B2

## Context

Every sibling repo re-creates the same skeleton by hand: a Cargo workspace with `resolver = "3"`, one of three slightly different lint blocks, a `deny.toml` that may or may not ban OpenSSL, a Makefile with (or without) the `gc` target, a GitHub Actions pipeline with SHA-pinned actions, a cargo-chef Dockerfile, and a pnpm workspace with source-exporting packages. This feature establishes that skeleton once, in this repository, as both the home of the shared crates and the reference other repos copy from. It also delivers the adoption surface promised by the constitution: `llms.txt` and `llms-full.txt` generated from the crates themselves.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Contributor builds and tests the shared workspace (Priority: P1)

A contributor clones the repo on a machine with a Rust toolchain installed, runs one command, and gets the pinned toolchain, a full build, lint, and test pass without any manual setup. The result is identical in CI.

**Why this priority**: Nothing else in this repository can be implemented or verified until the workspace compiles and the gates run. Every later feature depends on it.

**Independent Test**: Fresh clone → `make check` passes with zero warnings; CI on the same commit is green.

**Acceptance Scenarios**:

1. **Given** a fresh clone and a machine with `rustup`, **When** the contributor runs `make check`, **Then** rustup installs the pinned toolchain (1.99.1 with `wasm32-unknown-unknown`), and fmt, clippy, test and deny all pass with no warnings.
2. **Given** a crate that introduces an `unsafe` block or an `unwrap()` outside tests, **When** `make lint` runs, **Then** the build fails with the offending location reported.
3. **Given** a dependency that pulls in `openssl-sys` or `native-tls`, **When** `make deny` runs, **Then** the gate fails naming the banned crate and the path that introduced it.
4. **Given** a pull request, **When** CI runs, **Then** the fmt, clippy, test, deny and docker-build jobs run on SHA-pinned actions and the result is reported per job.

---

### User Story 2 - Adopter discovers and wires a crate from `llms.txt` (Priority: P1)

A developer (or an AI agent acting for one) working in another repo opens `llms.txt` at the repo root, finds the crate for their need, reads its one-paragraph summary and canonical wiring snippet, and adds the git dependency pinned to a tag. `llms-full.txt` gives the complete per-crate reference in a single file.

**Why this priority**: "Adoptable in one line" is a constitutional principle and the stated purpose of the repository. Without the index, the crates are just code in a folder.

**Independent Test**: Delete `llms.txt`; `make llms` regenerates it byte-identically from crate metadata and README fragments; a CI job fails if the committed file drifts from the generated one.

**Acceptance Scenarios**:

1. **Given** the workspace contains N publishable crates, **When** `make llms` runs, **Then** `llms.txt` lists exactly N crates, each with name, one-line purpose, feature flags, and a link to its full section, in a stable order.
2. **Given** a crate's README changes, **When** CI runs without `make llms` having been re-run, **Then** the drift check fails and names the stale file.
3. **Given** an adopter follows the dependency snippet from `llms.txt`, **When** they add it to a `Cargo.toml`, **Then** the dependency resolves to a tagged git revision (never a branch).
4. **Given** `llms-full.txt`, **When** an agent reads it, **Then** every crate section contains: purpose, when not to use it, feature flags, environment variables it reads, the canonical wiring example, and the in-memory adapter name used for tests.

---

### User Story 3 - Maintainer runs hygiene without thinking about it (Priority: P2)

A maintainer runs `make build` repeatedly over weeks. Stale `target/` output and Docker build cache are trimmed automatically, never failing a build if the tools are missing or the Docker daemon is down.

**Why this priority**: Required by the global engineering rules; cheap to deliver; prevents the 11 GiB `target/` problem seen elsewhere. Not blocking for correctness.

**Independent Test**: With `cargo-sweep` uninstalled, `make build` prints a one-line note and succeeds; with it installed, `target/` artefacts older than `GC_DAYS` are removed.

**Acceptance Scenarios**:

1. **Given** `cargo-sweep` is not installed, **When** `make build` runs, **Then** a single note with the install command is printed and the build continues.
2. **Given** the Docker daemon is stopped, **When** `make gc` runs, **Then** the Docker step is skipped with a note and the target exits 0.
3. **Given** `GC_DAYS=3`, **When** `make gc` runs, **Then** only artefacts untouched for more than 3 days are removed.

---

### User Story 4 - Service author copies the container and CI templates (Priority: P2)

A service author in another repo copies `templates/Dockerfile` and `templates/ci.yml` from this repo, replaces the binary name, and gets a multi-stage cargo-chef build producing a distroless non-root image plus a pipeline that matches the fluxified deployment expectations (uid 65532, `/healthz` and `/readyz`, `PORT`).

**Why this priority**: Every deployed service repeats this; the template encodes the hard-won details (nonroot image, chef layering, SHA-pinned actions). Depends on US1 for the CI shape.

**Independent Test**: Build the template Dockerfile against the `apps/example-service` binary in this repo; the image runs as uid 65532 and answers `/healthz`.

**Acceptance Scenarios**:

1. **Given** the template Dockerfile and the example service, **When** `docker build` runs twice with only application code changed, **Then** the dependency cook layer is reused on the second build.
2. **Given** the built image, **When** inspected, **Then** it runs as uid 65532 with a read-only root filesystem compatible entrypoint and contains no shell.
3. **Given** the template CI file, **When** copied into a repo with the same Makefile targets, **Then** it runs unchanged.

---

### User Story 5 - Frontend contributor works in the pnpm workspace (Priority: P3)

A contributor installs with `pnpm`, and TypeScript packages under `packages/*` type-check, lint and test from the root. Packages export TypeScript source and are consumed via `workspace:*` with no build step.

**Why this priority**: Needed before feature 012 (TS packages) can land; low complexity.

**Independent Test**: `pnpm install && pnpm -r check` passes on a fresh clone.

**Acceptance Scenarios**:

1. **Given** a fresh clone, **When** `pnpm install` runs, **Then** the lockfile is honoured (`--frozen-lockfile` in CI) and all workspace packages link.
2. **Given** a package with a type error, **When** `pnpm -r check` runs, **Then** the failure names the package and file.

---

### Edge Cases

- A contributor has a newer stable Rust installed: `rust-toolchain.toml` still pins 1.99.1 and rustup installs it; the build must not silently use the newer compiler.
- A crate is added but not listed in `llms.txt`: the generator derives the list from workspace members, so the drift check fails until regenerated.
- A crate is internal-only (e.g. `xtask`): it is marked `publish = false` and excluded from `llms.txt`.
- `make gc` is run concurrently with a build: `cargo sweep` only removes files older than the window, so an in-progress build is unaffected.
- The Docker job in CI has no registry credentials: it builds with `--push=false` and never fails on auth.
- The `wasm32-unknown-unknown` target is missing locally: `rust-toolchain.toml` lists it, so rustup adds it on first use.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The repository MUST be a single Cargo workspace with `resolver = "3"`, members `crates/*` and `apps/*`, and workspace-level `[workspace.package]` (edition 2024, `rust-version = "1.99.1"`, license, repository), `[workspace.dependencies]` and `[workspace.lints]` that every member inherits.
- **FR-002**: `rust-toolchain.toml` MUST pin channel `1.99.1`, components `rustfmt` and `clippy`, and target `wasm32-unknown-unknown`.
- **FR-003**: Workspace lints MUST set `unsafe_code = "forbid"`, `clippy::all` and `clippy::pedantic` and `clippy::nursery` to warn, `clippy::correctness` and `clippy::suspicious` to deny, `clippy::unwrap_used` and `clippy::expect_used` to warn, with `clippy.toml` allowing unwrap/expect in tests. CI MUST treat warnings as errors.
- **FR-004**: `deny.toml` MUST ban `openssl`, `openssl-sys` and `native-tls`, restrict licenses to MIT, Apache-2.0, BSD-2/3-Clause, ISC, Unicode-3.0, Zlib and MPL-2.0, and fail on advisories and unknown registries.
- **FR-005**: `rustfmt.toml` MUST exist with the settings used across the sibling repos (2024 style edition, grouped imports, reordered).
- **FR-006**: Release and WASM profiles MUST be defined once in the root manifest: `release` with thin LTO, `codegen-units = 1`, `strip = true`; `wasm-release` inheriting release with `opt-level = "s"`.
- **FR-007**: A root `Makefile` MUST provide self-documenting targets `help`, `build`, `test`, `lint`, `fmt`, `fmt-check`, `deny`, `doc`, `check` (fmt-check + lint + test + deny), `llms`, `llms-check`, `gc`, `web-install`, `web-check`, and `build` MUST depend on `gc`.
- **FR-008**: The `gc` target MUST run `cargo sweep --time $(GC_DAYS)` (default 14) and `docker builder prune -f --max-used-space $(GC_DOCKER_KEEP)` (default 40GB), each skipped with a one-line note when the tool or daemon is unavailable, and MUST never exit non-zero because of hygiene.
- **FR-009**: `llms.txt` MUST be generated by an in-repo tool (`apps/xtask` subcommand `llms`) from workspace metadata plus a per-crate `llms.md` fragment, listing every `publish != false` crate and every `packages/*` package, and `llms-full.txt` MUST concatenate the full fragments. A `llms-check` target MUST fail when the committed files differ from generated output.
- **FR-010**: Every crate's `llms.md` fragment MUST contain the sections: Purpose, When not to use, Features, Environment, Wiring example, Test adapter. The generator MUST fail if a section is missing.
- **FR-011**: CI (`.github/workflows/ci.yml`) MUST run jobs fmt-check, clippy, test (`--locked`), cargo-deny, llms-check, docker build (no push) and web check, using SHA-pinned actions, `dtolnay/rust-toolchain` reading `rust-toolchain.toml`, and `Swatinem/rust-cache`.
- **FR-012**: A `templates/Dockerfile` MUST implement planner → cook → builder → runtime stages with `cargo-chef`, a runtime base of `gcr.io/distroless/cc-debian13:nonroot`, `USER 65532`, `EXPOSE ${PORT:-8080}`, and a comment block explaining each stage. `templates/ci.yml` MUST mirror the repo's own CI with placeholders for the binary name.
- **FR-013**: `apps/example-service` MUST exist as the thin binary that later features wire into; in this feature it is a minimal binary that prints its version, enough to exercise the Dockerfile and CI.
- **FR-014**: `pnpm-workspace.yaml` MUST declare `packages/*`; the root `package.json` MUST pin `packageManager` to the current pnpm and expose scripts `check`, `lint`, `test`; a shared `tsconfig.base.json` MUST be present.
- **FR-015**: Repository documentation MUST follow the constitution split: lightweight `README.md`, detailed `CONTRIBUTING.md` (setup, layout, lint policy, adding a crate checklist, release process), `docs/guides/` for adopter guides, `CHANGELOG.md` seeded with an Unreleased section, and `LICENSE`.
- **FR-016**: The repository MUST carry a license file. [NEEDS CLARIFICATION: MIT, `MIT OR Apache-2.0`, or BSD-3-Clause? Constitution allows any; `MIT OR Apache-2.0` is the Rust-ecosystem default and is assumed unless the user says otherwise.]
- **FR-017**: `renovate.json` MUST enable `pinGitHubActionDigests` and group Rust and pnpm updates.
- **FR-018**: Adding a new crate MUST require only: create `crates/<name>` with `llms.md`, set `[package] ... .workspace = true` fields; no edits to CI or the generator.

### Key Entities

- **Workspace member**: a crate under `crates/*` (library) or `apps/*` (binary). Attributes: name (`mbr-` prefix for libraries), publishable flag, feature list, `llms.md` fragment.
- **llms fragment**: per-crate markdown with the six mandated sections; the generator's only per-crate input beside `Cargo.toml`.
- **Template**: a file under `templates/` intended to be copied verbatim into another repo with placeholders replaced.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A fresh clone reaches a green `make check` with no manual steps beyond having `rustup` and `pnpm` installed.
- **SC-002**: CI wall time for the Rust gates on a warm cache is under 10 minutes for this workspace at the end of feature 012.
- **SC-003**: An adopter can go from opening `llms.txt` to a compiling dependency on any crate in under 5 minutes, using only the content of `llms.txt` and `llms-full.txt`.
- **SC-004**: Zero lint, deny, or drift exceptions are committed; `make check` and CI run the same commands.
- **SC-005**: Repeated `make build` over a two-week window keeps `target/` from growing past the sweep window without any manual cleanup.

## Assumptions

- The repository is published on GitHub under `mbround18` and consumed as a git dependency pinned to tags; crates.io publication is out of scope.
- Crate prefix is `mbr-` and TS scope is `@mbround18/`, per the constitution.
- The license is `MIT OR Apache-2.0` unless the user chooses otherwise (see FR-016).
- GitHub Actions is the CI system; Forgejo mirrors, if any, are out of scope.
- `cargo-sweep` is not installed automatically; the Makefile only suggests the install command.
- The example service is a placeholder here and becomes a real reference implementation across features 002–010.
