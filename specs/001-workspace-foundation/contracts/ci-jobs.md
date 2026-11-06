# Contract: CI jobs

`.github/workflows/ci.yml` and `templates/ci.yml` define the same jobs; a `templates-check` step diffs them (ignoring the `BIN` placeholder line).

| Job | Steps |
|---|---|
| `fmt` | checkout, toolchain, `make fmt-check` |
| `clippy` | checkout, toolchain, rust-cache, `make lint` |
| `test` | checkout, toolchain, rust-cache, `make test` |
| `integration` | checkout, toolchain, rust-cache, `make integration` (Postgres auth store, Docker) |
| `integration-events` | checkout, toolchain, rust-cache, `make integration-events` (NATS + Postgres containers, Docker) |
| `bindings` | checkout, toolchain, rust-cache, pnpm, node, `rustup target add wasm32-unknown-unknown`, `make web-install bindings-check wasm-check` (replaces 010's `wasm` job; 012 T011) |
| `deny` | checkout, cargo-deny-action |
| `llms` | checkout, toolchain, rust-cache, `make llms-check` |
| `k8s-check` | checkout, kubeconform (version + sha256 pinned), `make k8s-check`, then the same check on a copy without `readOnlyRootFilesystem` must fail (009 SC-006) |
| `probe` | matrix over native runners (`ubuntu-latest` x86_64, `ubuntu-24.04-arm` aarch64): `rustup target add <musl>`, `make probe-build PROBE_TARGET=<musl>` (static-link check + size < 2 MiB) (009 T039) |
| `web` | checkout, pnpm/action-setup, setup-node 26 LTS (cache pnpm), `make web-install web-check` |
| `e2e` | needs `web`, `test`; checkout, toolchain, rust-cache, pnpm, node, `make web-install`, `pnpm exec playwright install --with-deps chromium`, `make e2e`; uploads `apps/example-web/playwright-report` on failure (012 T011) |
| `docker` | checkout, setup-buildx, build-push-action `push: false`, `build-args: BIN=example-service` |

Triggers: `pull_request`, `push` to `main`, `workflow_dispatch`. Concurrency group per ref, cancel-in-progress. Permissions: `contents: read`. All actions pinned to full SHA.
