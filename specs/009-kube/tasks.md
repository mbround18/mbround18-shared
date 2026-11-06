# Tasks: Kubernetes Integration

**Input**: Design documents from `/specs/009-kube/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/

**Tests**: Requested by the spec (FR-012 offline mock tests, `integration` feature for kind, `make k8s-check`, CRD drift test). Unit tests are written first and must fail before the implementation task that follows them.

**Organization**: Tasks are grouped by user story. Story order follows priority: US1 (template, P1), US2 (controller + readiness, P1), US3 (client + PodEnv, P2), US4 (mbr-probe, P2), US5 (Flux + Events, P3), US6 (leader election, P3). US3's `PodEnv`/`client()` are small and are placed in Foundational because US2, US5 and US6 call them; US3's own phase covers the remaining `LazyClient`, builder and detection tests.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (US1–US6)
- Include exact file paths in descriptions

## Path Conventions

Cargo workspace: library in `crates/mbr-kube/`, binary in `apps/mbr-probe/`, manifests in `templates/k8s/`, guide in `docs/guides/kubernetes.md`. Tests live in `crates/mbr-kube/tests/*.rs` (integration-style) and `#[cfg(test)]` modules for pure helpers.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Workspace dependencies, crate skeletons, feature flags.

- [x] T001 Add to root `Cargo.toml` `[workspace.dependencies]`: `kube = { version = "4.2", default-features = false, features = ["client", "rustls-tls"] }`, `k8s-openapi = { version = "0.28", features = ["v1_33"] }`, `schemars = "1"`, `serde_yaml = "0.9"`, `tower-test = "0.4"`, `http-body-util = "0.1"`, `assert_cmd = "2"`, `humantime = "2"`; add `[profile.probe]` (inherits release, `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`); add `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` to `rust-toolchain.toml` targets
- [x] T002 Create `crates/mbr-kube/Cargo.toml` with workspace-inherited fields, `lints.workspace = true`, features `default = ["client"]`, `client`, `controller = ["client", "kube/runtime", "dep:mbr-health", "dep:mbr-server"]`, `crd = ["kube/derive", "dep:clap", "dep:serde_yaml", "dep:schemars"]`, `flux = ["client"]`, `leader = ["controller", "dep:mbr-testkit"]`, `events = ["client", "kube/runtime"]`, `testkit = ["dep:tower-test", "dep:http-body-util"]`, `integration = []`; dev-dependencies `tokio` (`macros`, `rt-multi-thread`, `test-util`), `tracing-test`, `mbr-testkit`, `serde_yaml`
- [x] T003 [P] Create `crates/mbr-kube/src/lib.rs` with `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]`, doc header placeholder, `mod error; pub use error::{Error, Result};` and `#[cfg(feature = ...)]` module declarations for `client`, `podenv`, `watch`, `controller`, `finalizer`, `crd`, `flux`, `lease`, `recorder`, `testkit`; all modules empty so the crate compiles under every feature combination
- [x] T004 [P] Create `apps/mbr-probe/Cargo.toml` (`publish = true`, deps `clap` with `derive`+`env`, `humantime`; dev-deps `assert_cmd`, `mbr-testkit-http`, `axum`, `tokio`) and `apps/mbr-probe/src/main.rs` stub returning `ExitCode::FAILURE`
- [x] T005 [P] Create `crates/mbr-kube/tests/fixtures/` with `kustomization.yaml` and `helmrelease.yaml` captured from the live cluster (`kubectl -n flux-system get kustomization roanoke -o yaml`, one `HelmRelease` with `Ready=False`), redacting nothing but confirming no secrets are present; add `crates/mbr-kube/tests/fixtures/kubeconfig.yaml` (two contexts, fake server URLs, no credentials)
- [x] T006 [P] Add `k8s-check`, `probe-build`, `test-integration` targets to `Makefile` per `contracts/templates-k8s.md` and `contracts/probe-binary.md` (bodies may be `@echo TODO` until T021/T051); document in `## help` text

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Error type, client bootstrap, `PodEnv`, and the offline mock testkit every story's tests use.

**⚠️ CRITICAL**: No user story work can begin until this phase is complete

- [x] T007 Implement `crates/mbr-kube/src/error.rs`: `#[non_exhaustive] Error { Kube, MissingEnv(&'static str), NotSynced(String), LeaseLost, Serde }` with `#[from]` for `kube::Error` and `serde_json::Error`, `Result<T>` alias; unit test that `Display` of each variant matches data-model.md
- [x] T008 [P] Write failing tests `crates/mbr-kube/tests/podenv.rs`: all three set → populated and `Debug` shows them; `NODE_NAME` unset → `None`; `POD_NAMESPACE` unset → `Error::MissingEnv("POD_NAMESPACE")`; `POD_NAME` empty string → `MissingEnv("POD_NAME")`; uses `HashMap` `Lookup` from 002, no process env
- [x] T009 [P] Write failing tests `crates/mbr-kube/tests/client.rs` (detection subset): `is_in_cluster_with` true only when `KUBERNETES_SERVICE_HOST` set and token exists in an in-memory `FileReader`; false for each half
- [x] T010 Implement `crates/mbr-kube/src/podenv.rs` (`PodEnv::from_env`, `from_lookup`) so T008 passes
- [x] T011 Implement `crates/mbr-kube/src/client.rs`: `client()` (`Client::try_default()` + one `info!`), `is_in_cluster()`, `is_in_cluster_with(lookup, files)` so T009 passes; leave `LazyClient`/`KubeClientBuilder` for US3
- [x] T012 Implement `crates/mbr-kube/src/testkit.rs`: `mock_client(handler)` over `tower_test::mock::pair` + `kube::Client::new(service, "default")`, and `MockApiServer` with `.list(items)`, `.watch(events)`, `.expect_patch(path, assert)`, `.status(code)`, `.client() -> (Client, PatchLog)`; self-test in `#[cfg(test)]` that a scripted `GET /api/v1/namespaces/default/pods` list round-trips through `Api::<Pod>::list`
- [x] T013 Write `crates/mbr-kube/README.md` skeleton and `crates/mbr-kube/llms.md` with the six section headings (001 contract) and the `client()` + `PodEnv` wiring example; `make llms` passes

**Checkpoint**: `cargo test -p mbr-kube --features testkit` green; `cargo build -p mbr-kube --no-default-features` compiles.

---

## Phase 3: User Story 1 - Deploy with the template (Priority: P1) 🎯 MVP

**Goal**: `templates/k8s/` renders a hardened Deployment/Service/HTTPRoute/Secret matching fluxified; `make k8s-check` validates it; the guide's deploy section exists.

**Independent Test**: `make k8s-check` passes; removing `readOnlyRootFilesystem` from a copy makes it fail; `kustomize build` of the example-substituted tree applies to a `kind` cluster and the example-service pod reaches Ready (integration).

### Tests for User Story 1

- [x] T014 [US1] Implement the real `k8s-check` Makefile target per `contracts/templates-k8s.md` (mktemp copy, `sed` example values, `kustomize build`, placeholder grep, `kubeconform -strict -kubernetes-version 1.33.0` with the CRDs-catalog schema location); run it now and confirm it **fails** (no manifests yet)
- [x] T015 [P] [US1] Add `.github/workflows/ci.yml` job `k8s-check`: SHA-pinned actions installing `kustomize` and `kubeconform`, runs `make k8s-check`, then a negative step: `yq 'del(.spec.template.spec.containers[0].securityContext.readOnlyRootFilesystem)'` on a copy and asserts `make k8s-check K8S_DIR=<copy>` exits non-zero (SC-006); mirror the job into `templates/ci.yml`

### Implementation for User Story 1

- [x] T016 [P] [US1] Write `templates/k8s/deployment.yaml` exactly per the field table in `contracts/templates-k8s.md` (placeholders, `imagePullSecrets`, pod + container `securityContext`, downward-API env, `PORT`, `envFrom.secretRef`, probes 30 s/10 s, `Recreate`, resources, `/tmp` emptyDir, hand-bump image comment)
- [x] T017 [P] [US1] Write `templates/k8s/service.yaml` and `templates/k8s/httproute.yaml` (`shared-gateway`/`ingress` parentRef, `external-dns.alpha.kubernetes.io/hostname: __HOST__` on the Service)
- [x] T018 [P] [US1] Write `templates/k8s/kustomization.yaml` (resources, labels, `generatorOptions.disableNameSuffixHash`, prune-disabled annotation, `secretGenerator` with `envs: [secrets/__APP__.sops.env]`) and `templates/k8s/secrets/__APP__.sops.env.example`
- [x] T019 [US1] Write `templates/k8s/README.md` (copy → replace → `sops --encrypt` → commit → `flux reconcile`, placeholder list, what is deliberately absent and where fluxified keeps it); run `make k8s-check` → passes
- [x] T020 [US1] Update `apps/example-service/src/main.rs`: register a 003 `Readiness` flag `started` set true after `serve` binds, and log `PodEnv::from_env()` at `info` when `Ok`, `debug` when `Err` (FR-017); keep `main.rs` under 005's 60-line budget
- [x] T021 [US1] Write `crates/mbr-kube/tests/integration_kind.rs` test `template_deploys_example_service` (`#[ignore]`, `#[cfg(feature = "integration")]`): build the example-service image, `kind load`, apply the rendered template, wait for `Ready`, assert `HTTPRoute` `Accepted` condition; implement `make test-integration` (creates `kind` cluster `kindest/node:v1.33.*` when `KIND_CLUSTER` unset, runs `cargo test -p mbr-kube --features integration -- --ignored`)
- [x] T022 [US1] Write the "Deploying with the template" and "Probe contract" sections of `docs/guides/kubernetes.md` (every step names a template file; FR-016 bullets 1–2)

**Checkpoint**: US1 complete; `make k8s-check` green in CI; template is copyable today.

---

## Phase 4: User Story 2 - Controller with finalizers and readiness (Priority: P1)

**Goal**: `reflect_into` gates `/readyz` on watcher sync; `run_controller` adds span, logging, shutdown; finalizer helpers are idempotent.

**Independent Test**: Offline: `tests/watch_readiness.rs`, `tests/controller.rs`, `tests/finalizer.rs` pass with `MockApiServer`. Integration: CR create → finalizer added → delete → cleanup → finalizer removed; readiness flips only after sync.

### Tests for User Story 2

- [x] T023 [P] [US2] Write failing tests `crates/mbr-kube/tests/watch_readiness.rs` per `contracts/watcher-readiness.md` invariants 1–4: readiness false before scripted list, true after first bookmark; two handles → body names only the unsynced one; 403 on list → stays false and exactly one `warn` per backoff (`tracing-test`); dropping `Watcher` aborts the sync task
- [x] T024 [P] [US2] Write failing tests `crates/mbr-kube/tests/finalizer.rs` per `contracts/controller.md` offline matrix: `ensure` → one PATCH with expected merge body, second call none; `remove` with `[foreign, F]` → `[foreign]`; with `[F]` → `null`; with `[foreign]` → no PATCH + `Ok(false)`; `ensure` on terminating object → `Ok(false)`, no PATCH
- [x] T025 [P] [US2] Write failing tests `crates/mbr-kube/tests/controller.rs`: scripted one-object list + `reconcile` returning `Err` → `error_policy` called once, `warn` captured, span `mbr_kube.reconcile` has `k8s.namespace.name` and `k8s.configmap.name`; `shutdown_on(ready(()))` → returns `Ok(())` before a second scripted object is reconciled; `default_error_policy(5s)` returns `Action::requeue(5s)`

### Implementation for User Story 2

- [x] T026 [US2] Implement `crates/mbr-kube/src/watch.rs`: `Watcher<K>`, `reflect_into`, `reflect_into_with`, spawned `wait_until_ready` → `ReadinessHandle::set_ready(true)`, `default_backoff`, `warn` per attempt, abort-on-drop; T023 passes
- [x] T027 [US2] Implement `crates/mbr-kube/src/finalizer.rs`: `ensure`, `remove`, `reconcile_with` (wrapping `kube::runtime::finalizer::finalizer`), `FinalizerError<E>`; T024 passes
- [x] T028 [US2] Implement `crates/mbr-kube/src/controller.rs`: `ControllerRun` (`new`, `shutdown_on`, `run`), `run_controller`, `default_error_policy`, span + logging per contract, default shutdown `mbr_server::shutdown_signal()`; leave `when_leader` hook as `#[cfg(feature = "leader")]` stub for US6; T025 passes
- [x] T029 [US2] Write `crates/mbr-kube/examples/controller.rs`: a `ConfigMap`-owned demo CR (`#[derive(CustomResource)]` behind `crd`) using `run_controller` + `finalizer::reconcile_with` + `CrdArgs` subcommand; ensure `cargo build -p mbr-kube --examples --features controller,crd` runs in CI `clippy` job
- [x] T030 [US2] Add integration tests to `crates/mbr-kube/tests/integration_kind.rs`: `cr_lifecycle_adds_and_removes_finalizer`, `readiness_flips_after_sync` (`/readyz` 503 → 200 through `mbr-health` router), `sigterm_completes_controller_stream` (send SIGTERM to a spawned example binary, exit within drain timeout)
- [x] T031 [US2] Write the "Writing a controller" section of `docs/guides/kubernetes.md` (`run_controller`, `error_policy`, finalizer naming, readiness wiring, shutdown) and extend `crates/mbr-kube/llms.md` wiring example

**Checkpoint**: both P1 stories complete; `cargo test -p mbr-kube --features controller,testkit` green offline.

---

## Phase 5: User Story 3 - Pod identity and API client (Priority: P2)

**Goal**: Finish the client surface: `LazyClient`, `KubeClient::builder()`, kubeconfig fixture resolution.

**Independent Test**: `tests/client.rs` passes with no network: builder resolves the fixture kubeconfig context; `LazyClient::get()` twice invokes init once; failed init retries.

### Tests for User Story 3

- [x] T032 [US3] Extend `crates/mbr-kube/tests/client.rs` with failing tests: `KubeClient::builder().context("b").lookup(map{KUBECONFIG: fixture}).finish()` yields a client whose `default_namespace()` matches context `b`; `LazyClient` counts one init across two `get()` (init fn injected via `LazyClient::with_init` test hook or `KUBECONFIG` pointing to the fixture); init error on first call → second call retries and succeeds

### Implementation for User Story 3

- [x] T033 [US3] Implement `LazyClient` (`tokio::sync::OnceCell`, `get`, `Default`) and `KubeClient::builder()` with `context`, `namespace`, `lookup`, `finish` in `crates/mbr-kube/src/client.rs`; T032 passes
- [x] T034 [US3] Write the "Downward-API env and client bootstrap" section of `docs/guides/kubernetes.md` and the env table in `crates/mbr-kube/README.md` from `contracts/client-config.md`

**Checkpoint**: US3 complete.

---

## Phase 6: User Story 4 - `mbr-probe` for distroless images (Priority: P2)

**Goal**: Static musl binary, `live|ready`, exit codes per `contracts/probe-binary.md`, wired into `templates/Dockerfile`.

**Independent Test**: `apps/mbr-probe/tests/probe.rs` against `mbr_testkit_http::spawn`; CI size gate < 2 MiB; `docker run --rm <image> /mbr-probe live` exits 0 against the example-service image.

### Tests for User Story 4

- [x] T035 [P] [US4] Write failing tests `apps/mbr-probe/tests/probe.rs` with `assert_cmd`: 200 on `/readyz` → exit 0, empty stderr; 503 → exit 1, stderr contains `503`; closed port with `--timeout 500ms` → exit 1 within 700 ms; `--url https://x` → exit 2; no `PORT`/`--port`/`--url` and refused → stderr mentions `defaulted to 8080`
- [x] T036 [P] [US4] Unit tests in `apps/mbr-probe/src/main.rs` `#[cfg(test)]`: status-line parser (`HTTP/1.1 503 Service Unavailable` → 503; garbage → error), `Target` resolution precedence (`--url` > `--host/--port` > `PORT` > default)

### Implementation for User Story 4

- [x] T037 [US4] Implement `apps/mbr-probe/src/main.rs`: clap `Probe {Live, Ready}` + options, `std::net::TcpStream::connect_timeout`, read/write timeouts, HTTP/1.1 request, status-line parse, exit-code mapping, stderr messages per contract; T035/T036 pass
- [x] T038 [US4] Add `probe` stage to `templates/Dockerfile` (musl build of `mbr-probe` with `--profile probe`), `COPY --from=probe ... /mbr-probe`, `HEALTHCHECK CMD ["/mbr-probe", "live"]`; verify `docker build` of example-service and `docker run --rm <image> /mbr-probe live` with the service up (compose-free: `docker run -d` then `docker exec`)
- [x] T039 [P] [US4] Add CI job `probe`: build for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` (cross via `cargo-zigbuild` or `cross`, SHA-pinned), `file` asserts statically linked, size gate `< 2097152` bytes; implement `make probe-build`
- [x] T040 [US4] Write `apps/mbr-probe/llms.md` (six sections) and the "`mbr-probe` in Dockerfiles" section of `docs/guides/kubernetes.md`

**Checkpoint**: US4 complete; probe copyable into every sibling Dockerfile.

---

## Phase 7: User Story 5 - Flux types and Events (Priority: P3)

**Goal**: Typed read-only `Kustomization`/`HelmRelease` with `ready_condition()`; `Events` wrapper that never fails.

**Independent Test**: `tests/flux_fixtures.rs` deserialises captured YAML and reports the `Ready` condition; `tests/events.rs` asserts the posted Event body and that a 500 from the mock is swallowed at `debug`.

### Tests for User Story 5

- [x] T041 [P] [US5] Write failing tests `crates/mbr-kube/tests/flux_fixtures.rs`: `serde_yaml::from_str::<Kustomization>(fixture)` → `spec.path`, `spec.source_ref.kind == "GitRepository"`, `status.last_applied_revision` typed; unknown field survives round-trip via `extra`; `HelmRelease` with `Ready=False` → `ready_condition()` is `Some` with `status == "False"` and the fixture's reason; `Api::<Kustomization>::namespaced(mock, "flux-system").get("roanoke")` hits `/apis/kustomize.toolkit.fluxcd.io/v1/namespaces/flux-system/kustomizations/roanoke`
- [x] T042 [P] [US5] Write failing tests `crates/mbr-kube/tests/events.rs`: `Events::with_instance(mock, "mbr-example-controller", "pod-0").normal(&obj_ref, "Reconciled", "note")` → POST to `/apis/events.k8s.io/v1/namespaces/default/events` with `type: Normal`, `reason`, `reportingController`, `reportingInstance: pod-0`; mock returns 500 → call completes, `debug` log captured, no panic; `Events::new` with `POD_NAME` in lookup sets the instance

### Implementation for User Story 5

- [x] T043 [P] [US5] Implement `crates/mbr-kube/src/flux.rs` per data-model.md (structs, `impl Resource` by hand, `FluxObject` trait, `ready_condition`); T041 passes
- [x] T044 [P] [US5] Implement `crates/mbr-kube/src/recorder.rs` (`Events::new`, `with_instance`, `normal`, `warning`, swallow + `debug`); T042 passes
- [x] T045 [US5] Write the "Reading Flux state" and "Emitting events" sections of `docs/guides/kubernetes.md`; extend `llms.md` features list

**Checkpoint**: US5 complete.

---

## Phase 8: User Story 6 - Opt-in leader election (Priority: P3)

**Goal**: `LeaderElection` over `coordination.k8s.io/v1 Lease` with client-go defaults; `ControllerRun::when_leader` pauses the stream.

**Independent Test**: `tests/lease.rs` with `FakeClock` and `MockApiServer`: acquire when unheld, renew, lose on expired renew; `when_leader` pulls no items while not leading. Integration: two instances, one lease holder, handover after `lease_duration`.

### Tests for User Story 6

- [x] T046 [P] [US6] Write failing tests `crates/mbr-kube/tests/lease.rs`: unheld Lease → `create`/`patch` with `holderIdentity = pod_name`, `is_leader()` true, `changes()` emits `true`; held by other with fresh `renewTime` → stays false, no PATCH; held by other with `renewTime + 15s < FakeClock::now()` → acquires, `leaseTransitions + 1`; renew fails (mock 500) past `renew_deadline` → `run()` returns `Err(Error::LeaseLost)`, `is_leader()` false
- [x] T047 [P] [US6] Add to `crates/mbr-kube/tests/controller.rs`: `when_leader` with `is_leader == false` → scripted object not reconciled; flip to `true` via test hook → reconciled once; flip to `false` mid-reconcile → in-flight completes, next object not pulled

### Implementation for User Story 6

- [x] T048 [US6] Implement `crates/mbr-kube/src/lease.rs` per research R8 (acquire/renew/lose loop, `Clock` injection, `AtomicBool` + `watch` channel, defaults 15 s/10 s/2 s); T046 passes
- [x] T049 [US6] Implement `ControllerRun::when_leader(&LeaderElection)` in `crates/mbr-kube/src/controller.rs` (stream gated on `changes()`; in-flight completes); T047 passes; verify `cargo build -p mbr-kube --features controller` (no `leader`) links no `coordination` types (`cargo tree -e features` + `nm`-free check via `--no-default-features` build log)
- [x] T050 [US6] Add integration test `two_replicas_one_leader_handover` to `crates/mbr-kube/tests/integration_kind.rs` (two in-process elections, kill leader, second acquires within `lease_duration`)
- [x] T051 [US6] Write the "When to enable leader election" section of `docs/guides/kubernetes.md` (`replicas: 1` + `Recreate` is the norm; opt in only for rollout overlap; RBAC `leases` verbs snippet)

**Checkpoint**: all six stories complete.

---

## Phase 9: Polish & Cross-Cutting Concerns

**Purpose**: CRD helpers (consumed by the example and guide), docs, llms fragments, final gates.

- [x] T052 [P] Write failing test `crates/mbr-kube/tests/crd_drift.rs`: `print_yaml::<ExampleCr>()` equals committed `crates/mbr-kube/examples/crds/examplecrs.mbround18.dev.yaml` byte for byte; `write_all(tempdir, &[ExampleCr::crd])` writes `<plural>.<group>.yaml`; `CrdArgs { out: None }.run` prints to stdout
- [x] T053 Implement `crates/mbr-kube/src/crd.rs` (`print_yaml`, `write_all`, `CrdArgs`) so T052 passes; commit the generated YAML; document the drift test in the guide's "CRD generation" section
- [x] T054 [P] Finish `docs/guides/kubernetes.md`: table of contents, cross-links to template files and API names, FR-016 coverage check (deploy, probe contract, downward-API, mbr-probe, controller, CRD + drift, Flux, leader election)
- [x] T055 [P] Finish `crates/mbr-kube/llms.md` and `apps/mbr-probe/llms.md` (six sections each: Purpose, When not to use, Features, Environment, Wiring example, Test adapter) and the `lib.rs` doc header doctest; run `make llms` and commit `llms.txt`/`llms-full.txt`
- [x] T056 Verify SC-005: `cargo build -p mbr-kube --no-default-features` compiles and `cargo tree -p mbr-kube --no-default-features -e features | grep -c kube-runtime` is 0; add as a CI step in the `clippy` job
- [x] T057 Add `CHANGELOG.md` entry (Unreleased: `mbr-kube`, `mbr-probe`, `templates/k8s`, `make k8s-check`) and a one-line pointer in `CONTRIBUTING.md` to `docs/guides/kubernetes.md`
- [x] T058 Run `make check` (fmt-check, lint, test, deny, llms-check) and `make k8s-check`; run `make test-integration` once against a local `kind` cluster and record the result in the PR description; execute quickstart.md end to end

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: no dependencies.
- **Foundational (Phase 2)**: depends on Phase 1; T007 before T010–T012; T008/T009 (tests) before T010/T011. BLOCKS all stories.
- **US1 (Phase 3)**: depends on Phase 2 only through T020 (needs 003 `Readiness`); T014–T019 need only Phase 1. T014 before T016–T019 (fails first); T019 after T016–T018; T021 after T019 and T020.
- **US2 (Phase 4)**: depends on Phase 2 (T012 testkit). T023–T025 before T026–T028; T029 after T028 and T053 (uses `CrdArgs`; may stub the subcommand until T053 lands); T030 after T026–T028 and T021 (kind harness).
- **US3 (Phase 5)**: depends on T011. Independent of US2.
- **US4 (Phase 6)**: depends on Phase 1 only (T004). Independent of the library.
- **US5 (Phase 7)**: depends on T012 and T010 (`PodEnv` for `reportingInstance`).
- **US6 (Phase 8)**: depends on US2 (T028) and T010.
- **Polish (Phase 9)**: T052 before T053; T053 before T029 is finalised; T055 after every `llms.md` edit; T058 last.

### User Story Dependencies

- **US1 (P1)**: standalone; MVP.
- **US2 (P1)**: needs Foundational; no other story.
- **US3 (P2)**: needs Foundational; no other story.
- **US4 (P2)**: needs Setup only.
- **US5 (P3)**: needs Foundational.
- **US6 (P3)**: needs US2.

### Within Each User Story

- Tests are written first and must fail (`cargo test` shows the failing test name) before the implementation task is started.
- Mock-client tests before kind integration tests; integration tests stay `#[ignore]` + `integration` feature.
- Guide/llms sections are the last task of each story so they describe shipped API.

### Parallel Opportunities

- Phase 1: T003–T006 in parallel after T001/T002.
- Phase 2: T008, T009 in parallel; T010, T011, T012 in parallel after their tests.
- US1: T015–T018 in parallel; US4 (T035–T040) can run alongside US1 entirely.
- US2: T023–T025 in parallel; T026–T028 in parallel.
- US5: T041/T042, then T043/T044 in parallel.
- US3, US4, US5 can proceed concurrently with US2 once Phase 2 is done.

---

## Parallel Example: User Story 2

```bash
# Tests first, in parallel:
Task: "Write failing tests crates/mbr-kube/tests/watch_readiness.rs"
Task: "Write failing tests crates/mbr-kube/tests/finalizer.rs"
Task: "Write failing tests crates/mbr-kube/tests/controller.rs"

# Then implementations, in parallel:
Task: "Implement crates/mbr-kube/src/watch.rs"
Task: "Implement crates/mbr-kube/src/finalizer.rs"
Task: "Implement crates/mbr-kube/src/controller.rs"
```

---

## Implementation Strategy

### MVP First (User Story 1 Only)

1. Phase 1 (Setup) → Phase 2 (Foundational; T020 needs it).
2. Phase 3 (US1): template + `make k8s-check` + CI job + guide deploy section.
3. **STOP and VALIDATE**: `make k8s-check` green; copy the template into a fluxified branch for `example-service` and confirm it applies to kind.

### Incremental Delivery

1. Setup + Foundational → crate compiles under every feature set, mock testkit ready.
2. US1 → template adopted by fluxified (MVP).
3. US2 → `k8s-reaper` and the meilisearch operator can migrate (SC-002).
4. US4 → sibling Dockerfiles gain `HEALTHCHECK` (SC-004); can land in the same PR as US1 since it is independent.
5. US3 → `LazyClient`/builder for `audit-mcp`/`fathom`.
6. US5, US6 → optional surfaces; ship when a consumer appears or in the same release as polish.
7. Polish → CRD helpers, guide, `llms.txt`, CHANGELOG.

### Verification slice per task (per global workflow rules)

Gate each task on `cargo test -p mbr-kube --features <touched features>` or `cargo test -p mbr-probe`, plus `cargo clippy -p <crate> --all-targets --features <touched> -- -D warnings`. `make k8s-check` only when `templates/k8s/` or the Makefile changes. Full `make check` + `make test-integration` once at T058.

---

## Notes

- [P] tasks = different files, no dependencies.
- Every `pub` item needs docs (`missing_docs` warn, CI `-D warnings`); no `unwrap`/`expect` outside `#[cfg(test)]` and `tests/`.
- `kube` 4.2 names: `Store::wait_until_ready` (spec's `wait_until_synced`), `Controller::graceful_shutdown_on`, `kube::runtime::finalizer::finalizer`, `events::{Recorder, Reporter}`; `k8s-openapi` feature `v1_33`.
- Commit after each task or logical group via the `gitops` MCP server (signed); one task per commit where practical.
- Stop at any checkpoint to validate the story independently.

## Implementation deviations

- **kube 5 / k8s-openapi 0.29** instead of 4.2 / 0.28: current stable line, same runtime names (`Store::wait_until_ready`, `Controller::graceful_shutdown_on`, `finalizer::finalizer`, `events::{Recorder, Reporter}`).
- **No version feature on the library dependency.** k8s-openapi forbids libraries from choosing one (two at once fail the build). `.cargo/config.toml` sets `K8S_OPENAPI_ENABLED_VERSION = "1.33"` for workspace builds; the dev-dependency enables `v1_33`; binaries choose their own.
- **`kube` is optional** behind `client` (default). With no features, `mbr-kube` is `PodEnv` + `Error` and compiles no Kubernetes crates; the `Error::Kube` variant is gated on `client`.
- **`serde-saphyr` instead of `serde_yaml`** (deprecated, unmaintained); already in kube's tree.
- **Testkit without `tower-test`.** `mock_client(handler) -> kube::Client` wraps the handler in `tower::service_fn`; no `JoinHandle`, and handler assertions fail on the calling task. `MockApiServer` keeps one queue per request kind (list, watch, patch, status) so watchers and reconcilers interleave; PATCH bodies are merge-applied to the last-seen object; `list`/`watch` take `IntoIterator`.
- **T005:** no HelmRelease on the cluster had `Ready=False`; `helmrelease.yaml` is `fathom-dev/podinfo` with Ready flipped to `False`/`InstallFailed` (noted in the file header). `spec.decryption` and `values` were dropped.
- **T006:** `k8s-check` renders into `target/k8s-check` (overwritten in place, no `mktemp`/`rm -rf`), uses `kubectl kustomize` when the `kustomize` binary is absent, and skips kubeconform locally with a note but fails in CI (`$CI` set) when it is missing. `make help` now lists targets containing digits.
- **T016–T019 / k8s-check:** `K8S_DIR` (default `templates/k8s`) lets CI's negative step point the check at a copy with `readOnlyRootFilesystem` deleted. Hardening is asserted by grepping the rendered manifests for the five required lines (kubeconform cannot see a missing optional field). CI pins kubeconform `v0.8.0` by SHA-256.
- **T020:** no new `started` flag. `mbr-server`'s `HealthRoutes` already registers `serving` and flips it after bind, so `/readyz` already reflects startup. T020 reduces to the `PodEnv` log. example-service depends on `mbr-kube` with `default-features = false`, so no Kubernetes client crates enter its tree.
- **T021:** the target is `make kind-integration`, not `test-integration`. The workspace target runs every `--ignored` test with `--all-features`, so the kind test skips unless `MBR_KUBE_IT=1` and refuses any context not named `kind-*`. Only the Gateway API CRDs are installed, with no gateway controller, so the test asserts that the `HTTPRoute` exists and was admitted rather than `Accepted`. The rendered Secret is applied with empty data because the example env file has blank values. `integration` started as `["client", "kube/runtime"]` (now `["controller"]`, see T030).
- **T023/T026 readiness API:** 003's `Readiness` declares flags up front (`Readiness::flags(&[..])`) and has no `register`, so the signature is `reflect_into(api, cfg, &readiness, "flag")`, which panics on an undeclared flag. The `/readyz` reason is 003's `not <flag>` (the first unmet flag), not `not synced: a, b`. The abort guard lives inside the stream, so dropping either the stream or the `Watcher` aborts the sync task. `Event::Init` does not reset the retry counter, so `attempt` counts consecutive failures. Tests capture logs with a local span-and-event recording layer instead of `tracing-test`.
- **T025/T028 span fields:** tracing field names must be static, so `k8s.{kind}.name` became `k8s.object.kind` plus `k8s.object.name`, alongside `k8s.namespace.name`. Shutdown before the first sync: kube holds its runner until the store is ready, so `Controller::run` would never end. `ControllerRun` stops polling in that case; nothing is in flight. The shutdown future needs only `Send`, because it runs in a task and kube receives a `Sync` watch receiver. Callbacks need `Send`, and `error_policy` also needs `Sync`. The `when_leader` hook is added with US6.
- **T024/T027:** `ensure` and `remove` merge-patch the full finalizer list together with the observed `resourceVersion`, so a concurrent writer gets 409 rather than having its finalizer silently dropped. `FinalizerError` adds `Invalid` for kube's `UnnamedObject` and `InvalidFinalizer`.
- **T029:** the example reconciles labelled ConfigMaps under the `controller` feature. The `crd` subcommand is added in T053, once `CrdArgs` exists. CI lints it through `make lint` (`--all-targets --all-features`).
- **T030:** the CR lifecycle uses a ConfigMap, because CRDs arrive with T053. `readiness_flips_after_sync` asserts the `Readiness` flag directly rather than going through `/readyz`; the HTTP mapping is 003's and is already tested there. `sigterm_completes_controller_stream` runs offline in its own test binary, `tests/sigterm.rs`: it sends SIGTERM to the test process against the mock API server. It does not spawn the example against kind. The two kind tests compile in CI but have not yet run against a cluster; that happens at the batch-end `make kind-integration`. `integration = ["controller"]`.
- **T032/T033:** with neither `.context()` nor `.lookup()`, `finish()` is `client()` (`Config::infer`, which in kube 5 tries the kubeconfig before in-cluster, the reverse of the contract's wording). With either, only the kubeconfig is read, and `KUBECONFIG` (a path list, merged) or `$HOME/.kube/config` comes from the lookup, so tests never touch the process env. `LazyClient` adds `with_init(f)` as the test seam, plus `is_initialized()`; `new()` stays `const`.
- **T035/T036:** the `defaulted to 8080` hint is asserted in a unit test of the message builder. An integration test would need port 8080 to be closed on the host, which is not deterministic (dev boxes and runners often have something on 8080). The integration suite asserts the hint is absent when `--port` is given. It also covers a silent listener (read timeout within the deadline), redirects as failures, and `PORT` from the environment. `PORT` is read by `main`, not by clap's `env`, so `resolve(cli, env_port)` tests precedence without touching the process env.
- **T038:** the `probe` stage builds for the stage's own architecture (`uname -m`), not `--platform=$BUILDPLATFORM`. A cross build would need a cross linker in the image, and the builder stage is not cross-platform either. The stage cooks its dependencies with cargo-chef like the builder. `HEALTHCHECK` adds `--start-period=10s`. Verified locally: `docker exec` of `/mbr-probe live` and `ready` exit 0 against the running example-service, and `--port 9` exits 1. The service needs `NATS_ALLOW_INLINE_FALLBACK=true` when there is no broker, so the kind test's placeholder Secret now carries it (it previously applied an empty Secret and the pod would have crash-looped).
- **T039:** CI builds each architecture on a native runner (`ubuntu-latest`, `ubuntu-24.04-arm`) instead of `cargo-zigbuild` or `cross`, so there is no cross toolchain to pin. `make probe-build` checks static linking with `file` as well as the size gate. Locally, `PROBE_BUILD="cargo zigbuild"` cross-builds aarch64. Sizes: x86_64 651,952 B, aarch64 529,784 B.
- **T041:** fixtures are parsed with `serde-saphyr` (the workspace YAML crate), not `serde_yaml`. Extra tests: a `Ready=True` from an older generation is not ready, a missing status is not ready, and the `HelmRelease` API path is asserted alongside the `Kustomization` one.
- **T042/T044:** `Events::from_lookup(client, controller, &lookup)` was added so the instance test reads `POD_NAME`/`POD_NAMESPACE` from a `HashMap` instead of the process env; `Events::new` delegates to it with `ProcessEnv`. `controller()` and `instance()` accessors were added for that assertion.
- **T043:** `FluxObject::is_ready` also requires the `Ready` condition's `observedGeneration` to be at least `metadata.generation` (when both are present), so a stale `Ready=True` after a spec change is not ready.
- **T046/T048:** expiry follows client-go and is measured on the candidate's own clock, from when it first saw the current Lease record (tracked by `resourceVersion`). It is not computed as `renewTime + leaseDuration < now`, which would trust the holder's clock. A stale Lease is therefore taken one `lease_duration` after it is first seen. Writes are `replace` (PUT) carrying the read `resourceVersion`, not PATCH, so racing candidates get a 409 (`Ok(false)`). The leader flag is the `watch` channel's value, with no separate `AtomicBool`. `try_acquire_or_renew()` is public as the single-step seam. The Lease is not released on shutdown. Tests run against an in-memory Lease endpoint (GET/POST/PUT with `resourceVersion` checks) and also cover an offline two-replica handover.
- **T047/T049:** the gate is `ControllerRun::gate_on(watch::Receiver<bool>)`, available without `leader`; `when_leader(&election)` is `gate_on(election.changes())`. A reconcile parked on a closed gate yields `Action::await_change()` at shutdown, so graceful shutdown never waits on leadership. The gate tests live in `tests/controller_gate.rs`, not `controller.rs`, because concurrent reconcile spans from other test threads made the scoped-subscriber span assertion flaky (tracing callsite interest is process-global). `controller` without `leader` compiles no `lease` module.
- **T050:** `integration` now implies `leader`. The kind test uses 4 s / 3 s / 0.5 s timings and asserts handover within `lease_duration` + 2 s.
- **T052/T053:** `ExampleCr` lives in `examples/support/example_cr.rs` and is shared with `tests/crd_drift.rs` via `#[path]`; the `controller` example gained `run` / `crd` subcommands (`required-features = ["controller", "crd"]`). `CrdArgs::run_to(crds, &mut impl Write)` is the testable form of `run`; `crd::file_name` and the `CrdFn` alias are public. `Error::Io` was added for `write_all`. YAML comes from `serde-saphyr`, so integer bounds render as `maximum: 10.0` (schemars emits floats; the API server accepts them).
- **T056:** the SC-005 check lives in `make deps-check` (already run by the CI `clippy` job), not as a separate step in `ci.yml`, so `templates/ci.yml` stays identical for `templates-check`. It fails on `kube-runtime` or `kube-client` in the featureless tree.
- **T058:** `make check` and `make k8s-check` pass locally (kubeconform absent, so schema validation is left to CI). `make kind-integration` was not run: it creates a kind cluster, which waits on the maintainer's go-ahead. The kind tests compile under `--features integration` but have never run against a real cluster.
- **kind run (2026-11-06, after 012):** the first `make kind-integration` failed all four tests because `KIND_KUBECONFIG` was the relative `target/kind-kubeconfig` and `cargo test` runs each test binary from the crate directory. It is now `$(CURDIR)/target/kind-kubeconfig`. With that fixed, all four ignored tests pass against a fresh kind cluster in 5.7 s: `template_deploys_example_service`, `readiness_flips_after_sync`, `cr_lifecycle_adds_and_removes_finalizer` and `two_replicas_one_leader_handover`. kubeconform was not installed, so `k8s-check` skipped schema validation.
