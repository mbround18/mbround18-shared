# Kubernetes, deployment (fluxified), CI, repo meta and TS tooling patterns

Extracted 2026-11-05. Source material for workspace-foundation and kube specs.

## 1. Fluxified deploy model (../fluxified)
- Flux Kustomization `roanoke`; apps live in `overlays/applications/<app>/` as either a HelmRelease from `mbround18/helm-charts` or raw manifests.
- Secrets: SOPS age-encrypted `secrets/*.sops.env` fed through `secretGenerator` with `disableNameSuffixHash` and prune disabled.
- Ingress: Cilium Gateway API, shared `shared-gateway` in namespace `ingress`, per-app `HTTPRoute`; external-dns on Cloudflare.
- Identity: Keycloak at `auth.boop.ninja`, realm `boop-ninja`.
- No image automation: image tags are bumped by hand in the overlay.
- Probes: liveness `GET /healthz` every 30s, readiness `GET /readyz` every 10s.
- Typical Deployment (bopomofo): `imagePullSecrets: docker-hub-pull-secret`, `runAsNonRoot`, `runAsUser: 65532`, `readOnlyRootFilesystem`, `allowPrivilegeEscalation: false`, `capabilities.drop: [ALL]`, `seccompProfile RuntimeDefault`, `envFrom secretRef`, `PORT` env, resources requests/limits, strategy `Recreate` for single-replica stateful-ish apps.

## 2. kube-rs usage (kube 4.2 / k8s-openapi 0.28)
- Client: `Client::try_default()` everywhere; audit-mcp lazy `OnceCell`; fathom in-cluster + `AuthLayer` impersonation (see auth report).
- Controllers (meilisearch operator): `Controller::new(...).run(reconcile, error_policy, ctx)`, hand-rolled finalizer add/remove, `.default_backoff()`; `Action::requeue`.
- k8s-reaper: reflector + `watcher` snapshot loop, `wait_until_synced`, store snapshots behind `Arc<RwLock>`, cycle timestamps feed health.
- CRDs: `#[derive(CustomResource, JsonSchema)]` + `crd` subcommand printing YAML; no CRD conversion webhooks.
- No leader election anywhere: replicas 1 + `Recreate`.
- Env: `POD_NAME`, `POD_NAMESPACE` via downward API read ad hoc.
- Events: none use `kube::runtime::events::Recorder`.

## 3. Repo meta (Cargo)
- `[workspace] resolver = "3"`, members `apps/*`, `crates/*`; three lint flavours seen (strict pedantic+nursery warn / correctness deny; moderate; none). `clippy.toml` allow-unwrap-in-tests only in finops/nats-map.
- k8s-reaper has the cleanest Dockerfile (cargo-chef planner → cook → builder → `gcr.io/distroless/cc-debian13:nonroot`), Makefile, CI and CONTRIBUTING.
- `gc` Makefile snippet (verbatim):
```make
GC_DAYS ?= 14
GC_DOCKER_KEEP ?= 40GB
.PHONY: gc
gc: ## Prune stale cargo output and docker build cache
	@if command -v cargo-sweep >/dev/null 2>&1; then cargo sweep --time $(GC_DAYS) >/dev/null; \
	else echo "note: cargo-sweep not installed (cargo install cargo-sweep --locked); skipping target/ cleanup"; fi
	@if docker info >/dev/null 2>&1; then docker builder prune -f --max-used-space $(GC_DOCKER_KEEP) >/dev/null; \
	else echo "note: docker daemon not running; skipping build-cache prune"; fi
build: gc
```
- CI: `dtolnay/rust-toolchain` + `Swatinem/rust-cache`, jobs fmt / clippy `-D warnings` / test `--locked` / cargo-deny / buildx build no-push; web job runs codegen and fails on drift; actions SHA-pinned; renovate `pinGitHubActionDigests`.
- Release: git tag → paws docker publish or `gh-reusable` workflows (note: references to `rust-build-n-test.yml` are broken; actual file is `.yaml`). No release-please.
- deny.toml (finops): ban `openssl`, `native-tls`; licenses allow MIT/Apache-2.0/BSD/ISC/Unicode/Zlib/MPL-2.0.

## 4. pnpm / TS tooling
- `pnpm-workspace.yaml` `packages/*` (+ `apps/*`), packages are private ESM exporting `./src/index.ts`, consumed `workspace:*`, no build step.
- ts-rs behind `ts` feature, exported by a test into `packages/schema/src`; tsify + wasm-bindgen cdylib contract crate built with `wasm-pack --target web --profile wasm-release`; GraphQL SDL + graphql-codegen (strictScalars, enumsAsTypes, typed-document-node).
- React 19, Vite 8, urql; Playwright per-feature projects; Vitest.

## Recommended (agent)
`mbr-kube`: client bootstrap, health probes tied to watcher sync, shutdown integration, watch/reflect helpers, controller run + finalizer helpers, CRD helpers + Flux types, opt-in Lease leader election, downward-API env struct, events Recorder wrapper. Plus `docs/guides` manifest snippets matching fluxified and a tiny `<prefix>-probe` healthcheck binary for distroless images (no curl).
