# Contributing

## Setup

- `rustup` installs the pinned toolchain (1.99.1, edition 2024, `wasm32-unknown-unknown`) from `rust-toolchain.toml` on first `cargo` call.
- `cargo install cargo-deny --locked`; optionally `cargo install cargo-sweep --locked` for `make gc`.
- Node 24+ and pnpm (`corepack enable`; the version is pinned in `package.json`).
- Docker for `make docker`.

`make check` runs what CI runs for Rust. `make web-check` runs the TypeScript side.

`make schema-check` fails if `packages/contracts/schema.graphql` drifted from the example service's schema; after an intended change run `make schema-bless` (refused when `CI` is set) and commit the file. `make wasm-check` builds the `contract` feature of `mbr-graphql-axum` and the `mbr-flags` core for `wasm32-unknown-unknown` (the target is in `rust-toolchain.toml`); it is part of `make check`.

## Layout

| Path | Holds |
|---|---|
| `crates/mbr-*` | Library crates. Agnostic core + adapters behind cargo features. |
| `apps/*` | Binaries: `example-service` (reference wiring), `xtask` (repo automation), `mbr-probe` (distroless health probe, `make probe-build`). |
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
5. Add a `CHANGELOG.md` entry under `Unreleased`.

## Hygiene

`make build` runs `make gc` first: `cargo sweep --time $(GC_DAYS)` (default 14 days) and `docker builder prune --max-used-space $(GC_DOCKER_KEEP)` (default 40GB). Both are best-effort and never fail the build.

Test containers are cleaned as we go. Every container a testkit helper or integration test starts carries the label `org.mbround18.shared=test`, and `scripts/clean-house.sh` removes exactly those, with their anonymous volumes. `make test`, `make integration`, `make integration-events` and `make test-integration` run it after the tests, whether they pass or fail. `make clean-house` runs it by hand and then `make gc`. Spec Kit runs the same target after `/speckit-implement` through the `after_implement` hook in `.specify/extensions.yml`.

When you add a container to a test, add `.with_label("org.mbround18.shared", "test")` to it. The script never touches unlabelled containers, named volumes or images, so other projects and Compose stacks on the same machine are safe. If a test binary from this checkout is still running, it skips and says so. `--dry-run` previews and `--force` overrides the running-test guard.

## Commits and releases

- Every commit is signed. Small, atomic commits; one feature per PR.
- Conventional-ish subjects: `feat(006): …`, `fix(mbr-config): …`, `docs: …`, `spec(NNN): …`.
- Releases are git tags `vX.Y.Z` cut from `main` after moving `Unreleased` in `CHANGELOG.md` to the version heading. All crates share the workspace version.
