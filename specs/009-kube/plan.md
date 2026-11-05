# Implementation Plan: Kubernetes Integration

**Branch**: `009-kube` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/009-kube/spec.md`

## Summary

Deliver `crates/mbr-kube`, a thin kube-rs 4.2 layer that owns the plumbing four sibling repos re-derive: client bootstrap with in-cluster detection and a lazy handle, a typed downward-API `PodEnv`, reflector/watcher helpers that mark a named 003 `ReadinessHandle` synced only after the initial list completes, a `run_controller` wrapper (default backoff, `mbr_kube.reconcile` span, 005 `shutdown_signal` integration, optional leader gate), idempotent finalizer helpers, CRD print/write/`clap` subcommand helpers, hand-typed Flux `Kustomization`/`HelmRelease` views, opt-in `Lease` leader election and a never-failing `Events` recorder. Alongside it: `apps/mbr-probe`, a static musl HTTP probe binary for distroless images, `templates/k8s/`, a placeholder-driven kustomize overlay that matches fluxified field for field (validated by `make k8s-check`), and `docs/guides/kubernetes.md`. Every module is a feature flag; default features are `client` only.

## Technical Context

**Language/Version**: Rust 1.99.1 (edition 2024) via `rust-toolchain.toml`; extra targets `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` for `mbr-probe` only.

**Primary Dependencies**: `kube = "4.2"` (features `runtime`, `derive`, `client`, `rustls-tls`; `derive` and `runtime` pulled only by the `crd`/`controller` features), `k8s-openapi = "0.28"` with feature **`v1_33`** (0.28 supports `v1_32`..`v1_36`; `v1_33` matches the target clusters and the `kind` node image per spec Assumptions; bumping it is a one-line change in the workspace `Cargo.toml`), `schemars = "1"` (the version kube 4.2 `derive` requires), `serde`, `serde_json`, `serde_yaml` (crd output), `tokio` (`sync`, `macros`), `tracing`, `futures`, `thiserror`, `clap` (behind `crd`). Workspace crates: `mbr-config` (002, `Lookup` for `PodEnv`), `mbr-health` (003, `Readiness`/`ReadinessHandle`), `mbr-telemetry` (004, span conventions only), `mbr-server` (005, `shutdown_signal`, dev-dependency in examples). Tests: `tower-test` (mock client), `hyper`/`http-body-util` (scripted responses), `mbr-testkit-http` (probe tests). `apps/mbr-probe`: `std` only plus `clap` (no TLS, no async).

**Storage**: N/A (Kubernetes API server is the only peer).

**Testing**: `cargo test -p mbr-kube --all-features` offline via `testkit::mock_client` (tower-test); `kind`-backed tests under `tests/integration_*.rs` behind the `integration` feature and `#[ignore]`; `make k8s-check` (kustomize + kubeconform + placeholder grep) as the manifest test; `mbr-probe` tested against a `mbr-testkit-http::spawn` server.

**Target Platform**: Linux x86_64/aarch64 containers on Kubernetes 1.33 with Gateway API v1 and Cilium; local dev against kubeconfig.

**Project Type**: Library crate + one thin binary + templates + guide, inside the existing Cargo workspace.

**Performance Goals**: `/readyz` reflects watcher sync within one probe period (10 s); `mbr-probe` under 2 MiB static, exits within `--timeout` (default 2 s); `cargo build -p mbr-kube --no-default-features` links no `kube::runtime` symbols.

**Constraints**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests; `#[non_exhaustive]` thiserror enum; secrets never appear (none handled here; `PodEnv` is `Debug`-printable by design); default features minimal; hardened pod defaults in every manifest.

**Scale/Scope**: 1 crate with 8 modules and 6 cargo features, 1 binary (~150 LOC), 6 template files, 1 guide, 1 example, ~40 unit tests, 4 integration tests.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS (justified) | `mbr-kube` is itself an adapter over kube-rs; there is no `mbr-kube-core` because the only "vendor" is the Kubernetes API and the spec names kube-rs types in its public API (`kube::Client`, `Store<K>`, `Action`). The health contract it feeds (`HealthCheck`/`Readiness`) lives in `mbr-health`, which is the core. Recorded in Complexity Tracking. |
| II. Adoptable in one line | PASS | `client()`, `PodEnv::from_env()`, `reflect_into(api, cfg, handle)` and `run_controller(..)` are each one call with env-var defaults; `llms.md` for both crate and binary; doctest wiring in `lib.rs`. |
| III. Modern Rust, strictly linted | PASS | Edition 2024, MSRV 1.99.1, workspace lints, `#[non_exhaustive] Error`, `Result<T>` alias, native `async fn`; features `client` (default), `controller`, `crd`, `flux`, `leader`, `events`, `integration`. |
| IV. Test-first & deterministic | PASS | Unit tests use `tower_test::mock` scripted responses (no network); `kind` only behind `integration` + `#[ignore]`; `mbr-probe` tests use an ephemeral local server; CRD drift test is pure. Leader election tests inject a `Clock` from `mbr-testkit`. |
| V. Observability & operability | PASS | `mbr_kube.reconcile` span with `k8s.namespace.name`/`k8s.<kind>.name`; watcher sync gates `/readyz` through 003; shutdown via 005 `shutdown_signal`; template sets `PORT`, downward-API env, probes, hardened `securityContext`. |
| Workspace layout | PASS | Library in `crates/mbr-kube`, binary in `apps/mbr-probe`, templates in `templates/k8s`, guide in `docs/guides/kubernetes.md`. |

Post-design re-check: no new violations. One justified entry in Complexity Tracking.

## Phase 0: Research

See [research.md](research.md). Decisions: `Client::try_default()` as the single bootstrap with `is_in_cluster()` as a pure predicate; `Store::wait_until_ready()` (kube 4.2 name for "synced") in a spawned task marks a named `ReadinessHandle`; `run_controller` is a builder over `Controller::run` so `.when_leader()` and `graceful_shutdown_on` compose; finalizer helpers are JSON merge patches plus a wrapper over `kube::runtime::finalizer::finalizer`; Flux types are hand-typed `impl Resource` structs (not `CustomResource` derive, not `DynamicObject`); leader election is a hand-rolled `Lease` loop (kube-rs has no built-in) with client-go defaults 15 s / 10 s / 2 s; `Events` wraps `Recorder` and swallows publish errors at `debug`; `mbr-probe` is `std::net` only on musl; the template is the bopomofo overlay minus app-specific resources with `__PLACEHOLDER__` tokens.

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `KubeClient`/`LazyClient`, `PodEnv`, `Watcher<K>`/`reflect_into`, `ControllerRun` builder and `run_controller`, `finalizer::{ensure, remove, reconcile_with}`, `crd::{print_yaml, write_all, CrdArgs}`, `flux::{Kustomization, HelmRelease, Condition}`, `LeaderElection`, `Events`, `Error`.

### Contracts

- [contracts/client-config.md](contracts/client-config.md): env vars read, precedence, in-cluster detection.
- [contracts/watcher-readiness.md](contracts/watcher-readiness.md): how a watcher registers with 003 `Readiness` and what `/readyz` says.
- [contracts/controller.md](contracts/controller.md): `run_controller` behaviour, span names, error policy, finalizer semantics.
- [contracts/templates-k8s.md](contracts/templates-k8s.md): exact manifest set, fields and placeholders; `make k8s-check`.
- [contracts/probe-binary.md](contracts/probe-binary.md): `mbr-probe` CLI, defaults and exit codes.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/009-kube/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── client-config.md
│   ├── watcher-readiness.md
│   ├── controller.md
│   ├── templates-k8s.md
│   └── probe-binary.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                          # add kube, k8s-openapi (v1_33), schemars, serde_yaml, tower-test to [workspace.dependencies]
Makefile                            # add k8s-check, probe-build targets
.github/workflows/ci.yml            # add k8s-check job, musl probe build job
crates/mbr-kube/
├── Cargo.toml                      # features: client (default), controller, crd, flux, leader, events, integration
├── README.md
├── llms.md
├── src/
│   ├── lib.rs                      # doc header + wiring doctest, re-exports, Error/Result
│   ├── error.rs                    # #[non_exhaustive] Error { Kube, MissingEnv, NotSynced, LeaseLost, Serde }
│   ├── client.rs                   # client(), is_in_cluster(), LazyClient, KubeClient builder
│   ├── podenv.rs                   # PodEnv::from_env / from_lookup
│   ├── watch.rs                    # reflect_into, Watcher<K>              [controller]
│   ├── controller.rs               # run_controller, ControllerRun, default_error_policy [controller]
│   ├── finalizer.rs                # ensure, remove, reconcile_with        [controller]
│   ├── crd.rs                      # print_yaml, write_all, CrdArgs        [crd]
│   ├── flux.rs                     # Kustomization, HelmRelease, Condition [flux]
│   ├── lease.rs                    # LeaderElection                        [leader]
│   ├── recorder.rs                 # Events                                [events]
│   └── testkit.rs                  # mock_client, mock_api_server, fixtures (cfg(any(test, feature="testkit")))
├── examples/
│   └── controller.rs               # run_controller + finalizers + crd subcommand (compiles in CI)
└── tests/
    ├── client.rs                   # in-cluster detection, kubeconfig fixture, LazyClient once
    ├── podenv.rs
    ├── watch_readiness.rs          # scripted list/watch; readiness flips after sync
    ├── controller.rs               # backoff, span, shutdown completes
    ├── finalizer.rs                # merge-patch bodies, idempotence, foreign finalizers
    ├── crd_drift.rs                # committed YAML vs generated
    ├── flux_fixtures.rs            # fixtures/kustomization.yaml, fixtures/helmrelease.yaml
    ├── lease.rs                    # FakeClock-driven acquire/renew/lose
    ├── events.rs                   # Recorder body, swallowed errors
    ├── fixtures/                   # captured YAML from the live cluster
    └── integration_kind.rs         # #[ignore] + feature integration: CR lifecycle, readiness, lease handover
apps/mbr-probe/
├── Cargo.toml                      # publish = true, no default features, std + clap only
├── llms.md
├── src/main.rs                     # live | ready subcommands, exit codes
└── tests/probe.rs                  # against mbr-testkit-http::spawn
apps/example-service/src/main.rs    # adopt PodEnv (optional, logged) + Readiness flag
templates/
├── Dockerfile                      # add `probe` stage copying /mbr-probe into runtime
└── k8s/
    ├── README.md
    ├── kustomization.yaml
    ├── deployment.yaml
    ├── service.yaml
    ├── httproute.yaml
    └── secrets/
        └── __APP__.sops.env.example
docs/guides/kubernetes.md
```

**Structure Decision**: One library crate under `crates/` with every optional surface behind a cargo feature (Principle III), one thin binary under `apps/` because `mbr-probe` is an executable with no library value, and manifests under `templates/k8s/` next to the existing `templates/Dockerfile` so adopters copy one directory. No `mbr-kube-core` split (see below).

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| Single `mbr-kube` crate instead of `mbr-kube-core` + `mbr-kube-kubers` adapter | The spec's public API is expressed in kube-rs types (`kube::Client`, `Api<K>`, `Store<K>`, `Action`, `CustomResourceExt`); there is exactly one Kubernetes client crate in the Rust ecosystem and no sibling repo wants another. The vendor-neutral contract this feature feeds (`HealthCheck`, `Readiness`) already lives in `mbr-health`. | A trait-only core would re-declare kube-rs's trait surface (`Resource`, `Api`) with nothing to swap in, adding a crate and a layer of generics for zero adopters; the constitution's "new crate needs a documented reason" cuts the other way here. |
