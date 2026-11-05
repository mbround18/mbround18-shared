# Research: Workspace Foundation

## R1. How to generate `llms.txt`
- **Decision**: An `xtask` binary (`apps/xtask`) using `cargo_metadata` to enumerate workspace members, reading each member's `llms.md`, validating the six sections, and rendering `llms.txt` (index) and `llms-full.txt` (concatenation). `--check` mode renders to memory and diffs against the committed files, exiting 1 on drift.
- **Rationale**: No network, no extra toolchain, unit-testable against a fixture workspace, same binary in Makefile and CI. The xtask pattern is already idiomatic in the Rust ecosystem.
- **Alternatives**: a `build.rs` (wrong place; runs per crate), a shell script with `cargo metadata | jq` (untested, brittle), `cargo-llms`-style external tool (nothing established exists).

## R2. Fragment format validation
- **Decision**: Require exactly these H2 headings in `llms.md`, in order: `Purpose`, `When not to use`, `Features`, `Environment`, `Wiring example`, `Test adapter`. Parse with `pulldown-cmark` and fail with crate name + missing heading.
- **Rationale**: Headings are what an LLM reader scans; strict ordering keeps `llms-full.txt` uniform.
- **Alternatives**: TOML metadata in `Cargo.toml` `[package.metadata.llms]` (hard to write multi-line examples), doc comments (ties adoption docs to rustdoc build).

## R3. Which members appear
- **Decision**: All members with `publish != false`, sorted by name; plus every `packages/*/package.json` that is not `"private": true`... correction: all TS packages are private in this repo (consumed via workspace/git), so include every `packages/*` that has an `llms.md`. Apps are excluded unless they have `llms.md` (example-service does, as a worked wiring reference).
- **Rationale**: Mirrors "what can I adopt". `publish=false` for `xtask` keeps dev tooling out.

## R4. Toolchain and target pin
- **Decision**: `rust-toolchain.toml` with `channel = "1.99.1"`, `components = ["rustfmt", "clippy"]`, `targets = ["wasm32-unknown-unknown"]`, `profile = "minimal"`.
- **Rationale**: User requirement; later features build contract crates for wasm32.

## R5. Lints
- **Decision**: Workspace `[workspace.lints.rust] unsafe_code = "forbid"`, `missing_docs = "warn"`; `[workspace.lints.clippy] all/pedantic/nursery = warn (priority -1)`, `correctness/suspicious = deny`, `unwrap_used/expect_used = warn`, `module_name_repetitions = allow`, `missing_errors_doc/missing_panics_doc = warn`. `clippy.toml`: `allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`. CI passes `-D warnings`.
- **Rationale**: Matches the strictest sibling flavour (finops/nats-map) which the constitution adopts.

## R6. deny.toml
- **Decision**: Lift finops' file: `[bans] deny = [openssl, openssl-sys, native-tls]`, `multiple-versions = "warn"`; `[licenses] allow = [MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib, MPL-2.0, CDLA-Permissive-2.0]`; `[advisories] yanked = "deny"`, unmaintained = "workspace"`; `[sources] unknown-registry = "deny", unknown-git = "deny"`, allow-git for `github.com/mbround18/*`.

## R7. License
- **Decision (assumed)**: `MIT OR Apache-2.0` with both license files. Flagged to the user; trivially changeable before the first tag.

## R8. CI actions
- **Decision**: `actions/checkout`, `dtolnay/rust-toolchain` (reads `rust-toolchain.toml`), `Swatinem/rust-cache`, `EmbarkStudios/cargo-deny-action`, `pnpm/action-setup`, `actions/setup-node`, `docker/setup-buildx-action`, `docker/build-push-action` (`push: false`). All pinned to a full SHA with a `# vX.Y.Z` comment; renovate `helpers:pinGitHubActionDigests` keeps them current.

## R9. Node/pnpm
- **Decision**: Node 24 LTS, pnpm 10 via `packageManager` field + corepack in CI (`pnpm/action-setup` reads it). `tsconfig.base.json`: `strict`, `module: ESNext`, `moduleResolution: Bundler`, `verbatimModuleSyntax`, `noUncheckedIndexedAccess`.

## R10. Dockerfile
- **Decision**: 4 stages: `chef` (rust image matching toolchain + `cargo-chef`), `planner` (`cargo chef prepare`), `builder` (`cargo chef cook --release` then `cargo build --release -p $BIN`), `runtime` (`gcr.io/distroless/cc-debian13:nonroot`, `COPY --from=builder /app/target/release/$BIN /usr/local/bin/app`, `USER 65532:65532`, `ENV PORT=8080`, `EXPOSE 8080`, `ENTRYPOINT ["/usr/local/bin/app"]`). `ARG BIN` is the single placeholder. No HEALTHCHECK (Kubernetes probes own that; `mbr-probe` arrives in 009).

## R11. Makefile gc
- **Decision**: Verbatim snippet from `docs/research/04-k8s-deploy-ci-meta-patterns.md` §3; `build: gc`.
