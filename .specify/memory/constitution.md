# mbround18-shared Constitution

The shared Rust workspace (`mbround18-crates` on disk, `mbround18-shared` by name) exists to
stop re-implementing the same auth, storage, server, telemetry, Kubernetes and MCP plumbing in
every project under `~/development`. Every crate here is a library first, adopted by copying one
dependency line, documented so an LLM can wire it in without reading the source.

## Core Principles

### I. Agnostic Core + Adapters (NON-NEGOTIABLE)

Every capability is split into a `*-core` crate that owns the domain traits and types, and one
or more adapter crates that implement those traits against a vendor or transport.

- A core crate MUST NOT depend on any vendor SDK, database driver, transport or HTTP framework.
  It MAY depend on `serde`, `thiserror`, `async-trait`-free native `async fn` in traits,
  `futures`, `tokio` (traits only), `tracing` and `secrecy`.
- Adapters live in sibling crates named `<capability>-<vendor>` (e.g. `mbr-auth-oidc`,
  `mbr-storage-postgres`, `mbr-events-nats`). Swapping an adapter MUST NOT touch business code.
- Every core crate SHIPS an in-memory adapter (`mem` feature or `*-mem` crate) that is the
  reference for tests and local development.
- Axum/Tower glue is itself an adapter (`mbr-auth-axum`, `mbr-server`): the core traits MUST be
  usable from a CLI, a job runner or an MCP server with no HTTP in the picture.
- Databases are the one permitted exception to trait abstraction: `sqlx` types MAY appear in
  the Postgres adapter's public API where typed queries make a trait pointless. The Postgres
  adapter still implements the core `Repository`/`HealthCheck` traits.

Rationale: the same OIDC client, pool builder and telemetry init exists in a dozen repos with
drift between copies. One core, many adapters, is what makes the copy disappear.

### II. Adoptable in One Line, Explained in One File

- The workspace MUST ship an `llms.txt` at the repo root (and `llms-full.txt` generated from
  crate docs) that lets an LLM pick the right crate, add it, and wire it in from a single read.
  Every crate's `README.md` and `lib.rs` doc header MUST contain a copy-pasteable wiring example
  that compiles as a doctest.
- Public APIs MUST be builder-first with sane defaults: `Thing::builder().finish()` MUST work in
  dev with env-var config. Typestate builders are preferred where a missing field is a
  compile error rather than a runtime panic.
- Crates are versioned together (`workspace.package.version`), released from tags, and consumed
  by sibling repos as git dependencies pinned to a tag until the first crates.io publish.
- Breaking changes require a `CHANGELOG.md` entry and a migration note in `docs/guides/`.

### III. Modern Rust, Strictly Linted

- Edition 2024, MSRV = the latest stable Rust at the time of each release (currently 1.99.1,
  pinned in `rust-toolchain.toml`). Features that need a newer compiler are adopted eagerly.
- `#![forbid(unsafe_code)]` in every crate. Workspace lints: clippy `pedantic` + `nursery` as
  warnings, `correctness`/`suspicious` denied, `missing_docs` warned on public items.
- Prefer native `async fn` in traits (RPITIT) with `Send` bounds via `trait_variant` or explicit
  `impl Future + Send` over `async_trait` boxing; use `dyn`-compatible wrapper traits only at
  the `Arc<dyn Trait>` boundary where object safety is actually needed.
- Prefer `thiserror` enums per crate with `#[non_exhaustive]`, a crate-level `Error` and a
  `Result<T>` alias. `anyhow`/`miette` are for binaries only.
- Secrets MUST be `secrecy::SecretString`/`SecretBox` end to end; `Debug` MUST redact.
- Feature flags gate adapters and optional integrations (`postgres`, `nats`, `otel`, `k8s`);
  default features MUST be minimal. Runtime behaviour toggles are runtime config, not cargo
  features (compile-time flags are allowed only for `#[cfg(debug_assertions)]` dev-only paths).

### IV. Test-First and Deterministic

- Core logic is TDD: contract tests are written against the core trait and run against every
  adapter (a `*-core` crate exports a `testkit` module with a `#[macro_rules]`/generic
  conformance suite that each adapter invokes).
- All tests MUST be deterministic: injected clocks (`Clock` trait), seeded RNG, no sleeps,
  `wiremock` for HTTP peers, `testcontainers` only behind an `integration` feature/`#[ignore]`.
- `cargo test --workspace --all-features` MUST pass offline (containers excluded).
- TypeScript counterparts in `packages/*` are tested with Vitest; browser flows with Playwright
  segmented per package.

### V. Observability and Operability Built In

- Every adapter emits `tracing` spans with stable names and OpenTelemetry semantic-convention
  attributes; `mbr-telemetry` is the single place that initialises subscribers, OTLP export,
  propagation and shutdown.
- Every adapter exposes `HealthCheck` so `mbr-server` can wire `/healthz` (liveness) and
  `/readyz` (readiness) automatically; Kubernetes probes in `fluxified` depend on these paths.
- Servers MUST implement graceful shutdown on SIGTERM/SIGINT with a drain timeout, honour
  `PORT`/`--port`, `STATIC_DIR`/`--static-dir`, `OTEL_*`, and read secrets from env or mounted
  files (`*_FILE` convention) so Kubernetes Secrets mount cleanly.

## Workspace Layout and Tooling

- Cargo workspace: `crates/*` for libraries (the product), `apps/*` only for thin example
  binaries and dev tools (e.g. `apps/example-service`, `apps/mbr-gen`). pnpm workspace:
  `packages/*` for TypeScript counterparts (`@mbround18/contracts`, `@mbround18/auth-client`,
  `@mbround18/api-client`), `apps/*` for example frontends. Never put library code in `apps/`.
- Crate names are prefixed `mbr-` on disk and on crates.io; the TS scope is `@mbround18/`.
- Shared Rust→TS contracts are generated (`ts-rs`/`tsify` + WASM where types must execute in the
  browser) into `packages/contracts`; GraphQL schemas are built in a WASM-compatible crate and
  consumed by backend and frontend from the same SDL.
- `Makefile` targets: `build`, `test`, `lint`, `fmt`, `doc`, `llms` (regenerate `llms*.txt`),
  `gc` (`cargo sweep --time ${GC_DAYS:-14}` + `docker builder prune --max-used-space`), and
  `build` depends on `gc`. Hygiene never fails a build.
- CI (Forgejo + GitHub reusable workflows): fmt, clippy `-D warnings`, test, `cargo deny`,
  `cargo doc -D warnings`, llms.txt freshness check, pnpm lint/test, release on tag.
- Dockerfiles are multi-stage with `cargo-chef`; frontends are built separately and served from
  `--static-dir`, never embedded in the binary.
- Every commit is GPG-signed via the `gitops` MCP server. Commit as you go, one spec or one
  task per commit.

## Development Workflow

- Spec-driven: every crate family starts as a `/speckit-specify` spec under `specs/NNN-*`,
  then `/speckit-plan`, `/speckit-tasks`, `/speckit-implement`. All specs are written and
  reviewed before implementation begins; implementation then proceeds one spec at a time in
  dependency order.
- A spec is "done" when: all adapters pass the core conformance suite, docs/doctests compile,
  `llms.txt` lists the crate, an example in `apps/` or `examples/` exercises it, and at least
  one sibling repo could adopt it with a diff that only removes code.
- Prefer the smallest valid solution. A new crate needs a documented reason it cannot be a
  module or a feature flag of an existing one.

## Governance

This constitution supersedes any other convention in the repo. Amendments are a commit that
edits this file, bumps the version below, and notes the rationale in the commit message.
Specs, plans and PR reviews MUST cite the principle a design decision satisfies, and the
Complexity Tracking table in every plan MUST justify any deviation.

**Version**: 1.0.0 | **Ratified**: 2026-11-05 | **Last Amended**: 2026-11-05
