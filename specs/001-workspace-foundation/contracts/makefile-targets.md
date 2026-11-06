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
| `check` | `fmt-check lint test deny llms-check` | first failure |
| `gc` | cargo sweep + docker builder prune, both best-effort | always 0 |
| `web-install` | `pnpm install --frozen-lockfile` | pnpm's |
| `web-check` | `pnpm -r check && pnpm -r lint && pnpm -r test` | pnpm's |
| `docker` | `docker build -f templates/Dockerfile --build-arg BIN=$(BIN) -t $(IMAGE) .` | docker's |

Variables: `GC_DAYS=14`, `GC_DOCKER_KEEP=40GB`, `BIN=example-service`, `IMAGE=$(BIN):dev`.
