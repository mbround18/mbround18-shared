# Contributing

## Setup

- `rustup` installs the pinned toolchain (1.100.1, edition 2024, `wasm32-unknown-unknown`) from `rust-toolchain.toml` on first `cargo` call.
- `cargo install cargo-deny --locked`; optionally `cargo install cargo-sweep --locked` for `make gc`.
- Optional: install `sccache` yourself; when it is on `PATH`, `make` sets `RUSTC_WRAPPER=sccache` (an existing `RUSTC_WRAPPER` wins). CI does not install it.
- Node 24+ and pnpm (`corepack enable`; the version is pinned in `package.json`).
- Docker for `make docker`.

`make check` runs what CI runs for Rust. `make web-check` runs the TypeScript side.

CI runs those Makefile targets in containers through [paws](https://github.com/mbround18/paws): each job is `paws run --toolchain rust -- make <targets>` (`--image node:26-bookworm` for the web job), and the Docker build is `paws docker` (pull requests only, since `paws docker` publishes on a push to main). The jobs that need a Docker daemon (`test`, whose `--all-features` turns on Postgres-backed conformance tests, `integration`, `integration-events`), browsers (`e2e`, and `e2e-a11y`, which runs the `@mbround18/a11y` specs on their own with `make e2e-a11y`) or kubeconform (`k8s-check`) stay on the runner, because `paws run` has no service containers. To run a job's container locally, install paws and copy its `run:` line.

`make schema-check` fails if `packages/contracts/schema.graphql` drifted from the example service's schema; after an intended change run `make schema-bless` (refused when `CI` is set) and commit the file. `make bindings` regenerates the TypeScript contract (`cargo test --features ts` for each crate in `BINDINGS_CRATES`, then the `codegen` and `contract-hash` scripts of `@mbround18/contracts`); commit what it writes. `make bindings-check` runs it and fails when a generated file differs from the commit. `make wasm-check` runs `cargo check --target wasm32-unknown-unknown --no-default-features` for each crate in `WASM_CRATES` (such as `mbr-contract-kit`, `mbr-flags` and `mbr-dice`), adding `WASM_FEATURES_<crate>` (the target is in `rust-toolchain.toml`). Both targets live in `crates/mbr-contract-kit/mk/bindings.mk` and are part of `make check`. `make dice-wasm-test` runs the `mbr-dice` fixtures in WebAssembly. `make offline-wasm` builds `mbr-offline` with wasm-pack into `packages/offline/wasm` (browser) and `packages/offline/wasm-node` (vitest); `make offline-wasm-test` runs its wasm-bindgen tests and then the `@mbround18/offline` suite against that build, and `make e2e` builds it first. `make capture-wasm` does the same for the encounter-capture crates (spec 015): `mbr-capture-wasm` links `mbr-codes`, `mbr-people`, `mbr-encounters`, `mbr-gatherings`, `mbr-annotations` and `mbr-export` with their `wasm` features into one module for `@mbround18/capture` (`packages/capture/wasm` and `wasm-node`), and `make capture-wasm-test` runs those crates' wasm-bindgen tests and then the `@mbround18/capture` suite. Both need wasm-pack (CI pins v0.15.0). `cargo test -p mbr-contract-kit --all-features -- --ignored bindings` exercises that file in a temporary checkout (needs pnpm with a filled store, so run `make web-install` first); `make test-integration` includes it.

## Layout

| Path | Holds |
|---|---|
| `crates/mbr-*` | Library crates. Agnostic core + adapters behind cargo features. The encounter-capture group (015) is `mbr-tenancy`, `mbr-codes`, `mbr-people`, `mbr-encounters`, `mbr-gatherings`, `mbr-annotations`, `mbr-export` and `mbr-capture-wasm`; `docs/guides/encounter-capture.md` explains how they fit. |
| `apps/*` | Binaries: `example-service` (reference wiring), `xtask` (repo automation), `mbr-probe` (distroless health probe, `make probe-build`), `mbr` (project generator, toolchain doctor and MCP server; templates live in `crates/mbr-gen/templates`), `playground` (try the generation crates by hand, `make playground`), `audioops` (MCP server that checks a program's sound came out). |
| `packages/*` | TypeScript packages, `@mbround18/*` scope, pnpm workspace. |
| `templates/` | Dockerfile, CI workflow and the `k8s` Kustomize base for service repos to copy. `make k8s-check` renders and validates it; deployment is covered in `docs/guides/kubernetes.md`. |
| `docs/guides/` | Anything an adopter must learn. `docs/research/` is the pattern inventory the specs came from. |
| `specs/` | Spec-kit specifications, plans and task lists, one directory per feature. |

## Governance

`.specify/memory/constitution.md` is binding. In short: agnostic core + adapters; adoptable from `llms.txt` in one line; edition 2024 with `unsafe` forbidden, pedantic and nursery clippy at `-D warnings`; tests first and deterministic (inject `Clock` and `RandomSource`); tracing + `/healthz` + `/readyz` + graceful shutdown in every service.

## Lints and policy files

- `Cargo.toml` `[workspace.lints]`: `unsafe_code = forbid`, clippy `pedantic`/`nursery` warn, `correctness`/`suspicious` deny, `unwrap_used`/`expect_used` warn. CI sets `RUSTFLAGS=-D warnings`.
- `clippy.toml` allows `unwrap`/`expect` inside `#[cfg(test)]`; integration tests under `tests/` add `#![allow(clippy::unwrap_used, clippy::expect_used)]` at the top.
- `deny.toml` bans OpenSSL and native-tls, allows a fixed license list, denies yanked crates and unknown registries.
- Errors are `thiserror` enums marked `#[non_exhaustive]` with a stable `code()`. Secrets are `secrecy::SecretString`.

## Adding a crate

1. `cargo new --lib crates/mbr-<name>`; inherit `version`, `edition`, `rust-version`, `license`, `repository`, `authors` from the workspace and set `[lints] workspace = true`.
2. Core first, no adapters. Define the trait, ship `Memory<Thing>` and a `<thing>_conformance!` macro in the crate's testkit so adapters prove themselves.
3. Adapters behind features (`postgres`, `nats`, …). Integration tests that need a container go behind the `integration` feature and are marked `#[ignore]`; `make integration` runs the auth Postgres suite, `make test-integration` runs every ignored container test across the workspace (Docker required, four threads so containers are reused per crate).
4. Write `crates/mbr-<name>/llms.md` with the six sections (`Purpose`, `When not to use`, `Features`, `Environment`, `Wiring example`, `Test adapter`; see `specs/001-workspace-foundation/contracts/llms-fragment.md`). Run `make llms` and commit the regenerated `llms.txt` and `llms-full.txt`; CI fails on drift.
5. Add a changelog entry: a new file in `changelog.d/` (see its README), not an edit to `CHANGELOG.md`.

## Adding a package

1. `packages/<name>/` with the same shape as the others: `package.json` (`@mbround18/<name>`, `"type": "module"`, workspace version and license, `exports` pointing at `./src/*.ts` with `types` and `default`, scripts `check` = `tsc --noEmit`, `lint` = `eslint src`, `test` = `vitest run`), `tsconfig.json` extending `../../tsconfig.base.json`, `vitest.config.ts`, `README.md`, `llms.md` and `src/index.ts`. There is no build step: consumers compile the source.
2. Runtime libraries the consumer also uses (`react`, `urql`, `vite`, `@playwright/test`) are `peerDependencies`, repeated in `devDependencies` for the package's own tests. Other `@mbround18/*` packages are `workspace:*` dependencies; each one adds a line to the consumer's pnpm overrides (see `docs/guides/adopting-ts-packages.md`), so keep them few.
3. Tests first. Write the `*.test.ts` file next to the module, watch it fail, then write the code. Inject time, randomness, `fetch` and `location` so tests are deterministic.
4. No `any` (`@typescript-eslint/no-explicit-any` is an error under `strictTypeChecked`); use `unknown` and narrow. Imports of types use `import type`.
5. Export names, header values, paths and defaults as constants (for example `DEFAULT_PREFIX`, `VENDOR_GROUPS`) instead of repeating string literals, so consumers and tests share them.
6. Write `llms.md` with the same six sections as a crate. Run `make llms` and commit `llms.txt` and `llms-full.txt`.
7. If Node loads the package itself (a Vite, Vitest or Playwright config, or a test helper), add it to `PACKAGES` in `scripts/node-js.mjs`, point `default` in `exports` at `lib/*.js`, and commit what `make node-js` writes. Run it again after every change to `src/`. Add the package to `scripts/install-check.sh`.
8. If the package consumes generated contract files, run `make bindings` and commit the output; `make bindings-check` must pass. `make web-check` must pass.
9. Add the package to the README table, `docs/guides/adopting-ts-packages.md` and a changelog entry in `changelog.d/`.

## Hygiene

`make build` runs `make gc` first: `cargo sweep --time $(GC_DAYS)` (default 14 days) and `docker builder prune --max-used-space $(GC_DOCKER_KEEP)` (default 40GB). Both are best-effort and never fail the build.

`make gc-incremental` runs before `build`, `test` and `lint`. It caps `target/*/incremental` without emptying it. For each profile, it keeps the newest `GC_INCREMENTAL_KEEP` builds of each crate (default 2) and then drops the least recently used until the profile's incremental output is under `GC_INCREMENTAL_MAX_MB` (default 20480). It holds cargo's build locks while it prunes, so a profile that is building, in this shell or another, is skipped, not disturbed. `scripts/gc-incremental.sh --dry-run` shows what it would remove.

`make gc` also runs `make gc-build-dir`. Cargo 1.100+ writes build output to `target/<profile>/build/<crate>/<hash>/`, a layout cargo-sweep 0.8 does not understand. Cargo also writes a new `<hash>` dir for every feature set it builds a unit with, so a busy workspace outgrows any age limit. `scripts/gc-build-dir.sh` first keeps only the newest `GC_BUILD_KEEP` dirs (default 3, `0` turns it off) of each build unit, a crate plus its fingerprint name such as `lib-foo` or `test-lib-foo`, judged by their newest file. It then removes each remaining `<hash>` dir with no file modified within `GC_DAYS`, and any crate dir that leaves empty. A unit whose dir it removed but that is still in use is rebuilt once on the next build. Old-layout `build/<crate>-<hash>/` dirs stay with cargo-sweep. It holds the same cargo locks as `gc-incremental`, so a profile that is building is skipped. `scripts/gc-build-dir.sh --dry-run` reports what it would free.

Test containers are cleaned as we go. Every container a testkit helper or integration test starts carries the label `org.mbround18.shared=test`, and `scripts/clean-house.sh` removes exactly those, with their anonymous volumes. `make test`, `make integration`, `make integration-events` and `make test-integration` run it after the tests, whether they pass or fail. `make clean-house` runs it by hand and then `make gc`. Spec Kit runs the same target after `/speckit-implement` through the `after_implement` hook in `.specify/extensions.yml`.

When you add a container to a test, add `.with_label("org.mbround18.shared", "test")` to it. The script never touches unlabelled containers, named volumes or images, so other projects and Compose stacks on the same machine are safe. If a test binary from this checkout is still running, it skips and says so. `--dry-run` previews and `--force` overrides the running-test guard.

## Commits and releases

- Every commit is signed. Small, atomic commits; one feature per PR.
- Conventional-ish subjects: `feat(006): …`, `fix(mbr-config): …`, `docs: …`, `spec(NNN): …`.
- Releases are git tags `vX.Y.Z` cut from `main`. All crates share the workspace version.
  1. `make release-version V=X.Y.Z` bumps everything: the workspace version and the internal entries in `[workspace.dependencies]` (via `cargo set-version`, from `cargo-edit`), the lockfile, every `package.json`, tag references in docs and READMEs, the `mbr-gen` snapshots and `llms`, and moves the entries in `changelog.d/` into `CHANGELOG.md` under `[X.Y.Z] - today`. It lists anything else still naming the old version (for example a `#[deprecated(since = ...)]`) for you to check, and commits nothing.
  2. Review the diff, land it through a PR, then tag the merge commit with a signed `vX.Y.Z` tag.
- Crates depend on each other through `[workspace.dependencies]` in the root `Cargo.toml` (`mbr-x = { workspace = true }`), never with an inline `path`, so a release changes one manifest. Crates with default features are declared there without them; a member that wants the defaults says `default-features = true`.
