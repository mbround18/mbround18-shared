# Contract: Makefile targets

Other repos copy `templates/ci.yml`, which calls these targets. Names and semantics are stable.

| Target | Runs | Exit |
|---|---|---|
| `help` | prints `## `-annotated targets | 0 |
| `build` | `gc` then `cargo build --workspace --locked` | cargo's |
| `test` | `cargo test --workspace --locked --all-features` | cargo's |
| `test-integration` | `cargo test --workspace --locked --all-features -- --ignored --test-threads=4`; runs every `#[ignore]` container test (postgres, mongo, redis, minio) | cargo's |
| `lint` | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | clippy's |
| `fmt` | `cargo fmt --all` | 0 |
| `fmt-check` | `cargo fmt --all -- --check` | 1 on diff |
| `deny` | `cargo deny check` | deny's |
| `doc` | `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` | |
| `llms` | `cargo run -q -p xtask -- llms` | 0 |
| `llms-check` | `cargo run -q -p xtask -- llms --check` | 1 on drift |
| `check` | `fmt-check lint test deny llms-check templates-check deps-check bindings-check wasm-check` | first failure |
| `gc` | cargo sweep + docker builder prune, both best-effort | always 0 |
| `web-install` | `pnpm install --frozen-lockfile` | pnpm's |
| `web-check` | `pnpm -r check && pnpm -r lint && pnpm -r test` | pnpm's |
| `docker` | `docker build -f templates/Dockerfile --build-arg BIN=$(BIN) -t $(IMAGE) .` | docker's |
| `bindings` | (012, `crates/mbr-contract-kit/mk/bindings.mk`) `cargo test --locked -p <c> --features ts` per `BINDINGS_CRATES`, then `pnpm --filter @mbround18/contracts run codegen` and `run contract-hash` | first failure |
| `bindings-check` | `bindings`, then `git status --porcelain -- $(BINDINGS_PATHS)` must be empty | 1 on drift, listing the files |
| `wasm-check` | `cargo check --locked --target wasm32-unknown-unknown -p <c> --no-default-features [--features $(WASM_FEATURES_<c>)]` per `WASM_CRATES` (root: `mbr-contract-kit example-contracts mbr-graphql-axum mbr-flags`) | cargo's |
| `e2e` | `pnpm e2e` (build `apps/example-web`, run its Playwright suites) | pnpm's |

Variables: `GC_DAYS=14`, `GC_DOCKER_KEEP=40GB`, `BIN=example-service`, `IMAGE=$(BIN):dev`.
From `bindings.mk`: `BINDINGS_CRATES=example-contracts`, `WASM_CRATES`, `WASM_FEATURES_<crate>`, `CONTRACTS_PKG=packages/contracts`, `CONTRACTS_NAME=@mbround18/contracts`, `BINDINGS_PATHS`.
