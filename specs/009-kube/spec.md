# Feature Specification: Kubernetes Integration

**Feature Branch**: `009-kube`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-kube: client bootstrap, downward-API env, watcher/reflector helpers feeding readiness, controller runner with finalizers, CRD and Flux helpers, opt-in leader election, events Recorder, shutdown integration; apps/mbr-probe for distroless images; docs/guides/kubernetes.md and templates/k8s matching fluxified"

**Research**: `docs/research/04-k8s-deploy-ci-meta-patterns.md` §1–2 and "Recommended"

## Context

Four repos talk to the Kubernetes API with kube-rs and each one re-derives the same plumbing. `Client::try_default()` is called ad hoc in all of them; `audit-mcp` wraps it in a lazy `OnceCell`, `fathom` adds in-cluster detection. `k8s-reaper` builds a reflector + `watcher` loop with `wait_until_synced` and stores snapshots behind `Arc<RwLock>`, then hand-wires cycle timestamps into its health endpoint. The `meilisearch` operator hand-rolls finalizer add/remove around `Controller::run(reconcile, error_policy, ctx)` with `default_backoff`. `POD_NAME`/`POD_NAMESPACE` are read with bare `std::env::var` in three places. No repo uses `kube::runtime::events::Recorder`, none has leader election (replicas 1 + `Recreate` is the norm), and every deployment to `fluxified` starts by copying `overlays/applications/bopomofo/` and editing it by hand, which is how probe paths and security contexts drift. Distroless images cannot run `curl`, so container-level healthchecks are either omitted or implemented with a throwaway shell image. This feature puts the kube-rs plumbing in `mbr-kube`, the healthcheck binary in `apps/mbr-probe`, and the fluxified conventions in a copyable template, so a new service reaches the cluster with a diff that only removes code. It depends on 002-config (env loading), 003-errors-health-testkit (`HealthCheck`, `Readiness` atomics), 004-telemetry (spans) and 005-server (`shutdown_signal`, `/healthz`, `/readyz`).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service author deploys `example-service` into fluxified using only the template (Priority: P1)

A service author copies `templates/k8s/` into `overlays/applications/<app>/` in the `fluxified` repo, replaces the app name, image tag and hostname placeholders, encrypts one `secrets/<app>.sops.env`, and the service comes up behind the shared Cilium gateway with DNS, probes and a non-root hardened pod. No manifest line is written from memory.

**Why this priority**: Deployment is the end of every service's path and the place where conventions drift most. The template is the only artefact in this feature that every repo, Rust or not, consumes.

**Independent Test**: Apply the rendered template against the in-repo `apps/example-service` image with `kustomize build | kubeconform` and a `kind` cluster behind an `integration` feature; the pod becomes Ready, `HTTPRoute` is accepted, and the security context matches the fluxified bopomofo overlay field for field.

**Acceptance Scenarios**:

1. **Given** the template directory, **When** `kustomize build` runs with placeholders replaced, **Then** it emits a `Deployment`, `Service`, `HTTPRoute` and `secretGenerator`-backed `Secret` with no validation errors from `kubeconform` against Kubernetes 1.33 and Gateway API v1 schemas.
2. **Given** the rendered `Deployment`, **When** inspected, **Then** it has `imagePullSecrets: [docker-hub-pull-secret]`, `runAsNonRoot: true`, `runAsUser: 65532`, `readOnlyRootFilesystem: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: [ALL]`, `seccompProfile.type: RuntimeDefault`, a `PORT` env, `strategy.type: Recreate`, liveness `GET /healthz` with `periodSeconds: 30` and readiness `GET /readyz` with `periodSeconds: 10`.
3. **Given** the rendered `HTTPRoute`, **When** inspected, **Then** its `parentRefs` names `shared-gateway` in namespace `ingress` and the `Service` or route carries the `external-dns.alpha.kubernetes.io/hostname` annotation for the placeholder hostname.
4. **Given** the `kustomization.yaml`, **When** inspected, **Then** `secretGenerator` reads `secrets/<app>.sops.env` with `disableNameSuffixHash: true`, the image tag is a literal (no image automation markers), and the `Deployment` uses `envFrom.secretRef` for the generated secret.
5. **Given** `docs/guides/kubernetes.md`, **When** an author follows it end to end, **Then** every step references a template file or a `mbr-kube` API by name and none require reading `fluxified` for conventions.

---

### User Story 2 - Operator author runs a controller with finalizers and readiness (Priority: P1)

An author writing an operator calls `mbr_kube::client()`, builds a `Controller`, and passes a `reconcile` and `error_policy` to `run_controller`. Finalizer handling, backoff, and the "watcher has synced" readiness gate come from the crate. `/readyz` reports not-ready until the reflector store is populated.

**Why this priority**: This is the heaviest duplicated code (meilisearch operator, k8s-reaper) and the one with the most subtle failure modes (finalizer races, reporting Ready before the store is warm).

**Independent Test**: Against a `kind` cluster (`integration` feature) create a CR, observe the finalizer added, delete it, observe cleanup then finalizer removal; `Readiness` flips to ready only after `wait_until_synced` returns. Unit tests use a scripted `kube::Client` built from `tower_test::mock`.

**Acceptance Scenarios**:

1. **Given** a `Controller` and a `reconcile` returning `Action::requeue`, **When** `run_controller(controller, reconcile, error_policy, ctx)` runs, **Then** errors are retried with `default_backoff` and each reconcile is a `tracing` span named `mbr_kube.reconcile` with `k8s.namespace.name`, `k8s.<kind>.name` attributes.
2. **Given** a resource without the crate's finalizer, **When** `finalizer::ensure(api, name, FINALIZER)` runs, **Then** exactly one finalizer is added via a JSON merge patch and the call is idempotent on repeat.
3. **Given** a resource with `deletionTimestamp` set, **When** the reconcile's cleanup succeeds, **Then** `finalizer::remove` strips only the crate's finalizer and the object is garbage collected.
4. **Given** a reflector started with `reflect_into(readiness)`, **When** the initial list has not completed, **Then** `Readiness::is_ready()` is false and `/readyz` returns 503; once `wait_until_synced` resolves it returns 200.
5. **Given** the process receives SIGTERM, **When** `shutdown_signal()` from 005 fires, **Then** the controller stream completes within the drain timeout and the watcher is dropped cleanly.

---

### User Story 3 - Any pod knows its own identity and talks to the API server (Priority: P2)

A service running in-cluster calls `PodEnv::from_env()` and gets `pod_name`, `pod_namespace` and `node_name` as typed fields; `client()` detects in-cluster credentials or falls back to kubeconfig for local development, and an optional lazy handle avoids constructing a client until first use.

**Why this priority**: Small, used by every in-cluster binary, and a prerequisite for the Recorder, leader election and controller stories.

**Independent Test**: Set the three env vars in a unit test; `PodEnv::from_env()` succeeds; unset `POD_NAMESPACE`; it returns `Error::MissingEnv("POD_NAMESPACE")`. `client()` with a scripted kubeconfig resolves without network.

**Acceptance Scenarios**:

1. **Given** `POD_NAME`, `POD_NAMESPACE`, `NODE_NAME` are set, **When** `PodEnv::from_env()` runs, **Then** all three are populated and `Debug` prints them (none are secrets).
2. **Given** `NODE_NAME` is unset, **When** `PodEnv::from_env()` runs, **Then** `node_name` is `None` and `pod_name`/`pod_namespace` are still required.
3. **Given** `KUBERNETES_SERVICE_HOST` is set, **When** `client()` runs, **Then** in-cluster config is used; otherwise the default kubeconfig context is loaded.
4. **Given** `LazyClient::new()`, **When** `get().await` is called twice, **Then** `Client::try_default()` is invoked once.

---

### User Story 4 - Distroless image gets a working healthcheck (Priority: P2)

A Dockerfile author adds `COPY --from=... /mbr-probe /mbr-probe` and sets `HEALTHCHECK CMD ["/mbr-probe", "ready"]` or uses it as a Kubernetes `exec` probe. The binary GETs `/readyz` (or `/healthz`) on `PORT` and exits 0 on 2xx, 1 otherwise, with no shell or curl in the image.

**Why this priority**: Unblocks container-level and `exec`-style probes for every distroless image built from `templates/Dockerfile` (001). Independent of the kube-rs library.

**Independent Test**: Start `apps/example-service`, run `mbr-probe ready` and `mbr-probe live`; exit codes are 0; stop the service; both exit 1 within the timeout.

**Acceptance Scenarios**:

1. **Given** a service answering 200 on `/readyz`, **When** `mbr-probe ready` runs with `PORT=8080`, **Then** it exits 0 and prints nothing on success.
2. **Given** the service returns 503, **When** `mbr-probe ready` runs, **Then** it exits 1 and prints the status line to stderr.
3. **Given** no listener, **When** `mbr-probe live --timeout 2s` runs, **Then** it exits 1 within 2 seconds.
4. **Given** the built binary, **When** inspected, **Then** it is statically linked (`musl` target), under 2 MiB, and runs as uid 65532 inside `gcr.io/distroless/static`.

---

### User Story 5 - Operator reads Flux state and emits events (Priority: P3)

An author reading `fluxified` state deserialises `Kustomization` and `HelmRelease` status into typed structs without hand-writing them, and records Kubernetes `Events` on objects it reconciles through a `Recorder` wrapper that fills in the reporting controller name and instance.

**Why this priority**: Nice-to-have surface; adopters today use `DynamicObject` and skip events entirely.

**Independent Test**: Deserialise fixture YAML captured from the live cluster into `flux::Kustomization` and `flux::HelmRelease`; `ready_condition()` returns the expected `Ready` status. `Events::new(client, "mbr-example")` publishes an event visible on the object in a `kind` cluster.

**Acceptance Scenarios**:

1. **Given** a `Kustomization` object from the cluster, **When** deserialised into `flux::Kustomization`, **Then** `spec.path`, `spec.sourceRef`, `status.conditions`, `status.lastAppliedRevision` are typed and unknown fields are preserved via `#[serde(flatten)]`.
2. **Given** a `HelmRelease` whose `Ready` condition is `False`, **When** `ready_condition()` is called, **Then** it returns `Some(Condition { status: "False", reason, message })`.
3. **Given** `Events::new(client, "mbr-example-controller")`, **When** `normal(obj_ref, "Reconciled", "note")` is called, **Then** a `Normal` event with `reportingController` set and `reportingInstance` equal to `PodEnv::pod_name` is created.

---

### User Story 6 - Multi-replica controller opts into leader election (Priority: P3)

A controller that must run two replicas during rollout enables the `leader` feature, and only the lease holder runs the reconcile loop; the other replica stays Ready for probes but idle. Default is off because every current deployment is `replicas: 1` with `Recreate`.

**Why this priority**: No consumer needs it today; it is specified so that the shape is agreed and so that `run_controller` has a hook for it.

**Independent Test**: Two in-process instances against a `kind` cluster; exactly one acquires the Lease; killing it hands over within `lease_duration`.

**Acceptance Scenarios**:

1. **Given** two instances with `LeaderElection::new(client, "mbr-example", PodEnv)`, **When** both start, **Then** exactly one `is_leader()` is true and a `coordination.k8s.io/v1 Lease` named `mbr-example` exists in the pod namespace.
2. **Given** the leader exits, **When** `lease_duration` (default 15s) passes, **Then** the second instance acquires the lease and starts its controller.
3. **Given** the `leader` feature is disabled, **When** the crate compiles, **Then** no `Lease` types or `coordination` API calls are linked.

---

### Edge Cases

- Kubeconfig exists locally but points to an unreachable cluster: `client()` succeeds (it is lazy) and the first request fails with `Error::Kube`; readiness stays false, liveness stays true.
- `wait_until_synced` never completes because RBAC denies `list`: the reflector surfaces the 403 as `Error::Kube`, readiness stays false, and the error is logged once per backoff rather than per retry.
- Finalizer present from an older controller name: `finalizer::remove` leaves foreign finalizers untouched and never empties the array unless it contained only ours.
- A CRD struct adds a field: `#[serde(default)]` on status and `JsonSchema` derive keep old objects deserialisable; `crd` subcommand output changes and the drift test fails until the committed YAML is regenerated.
- Two watchers feed one `Readiness`: readiness is the conjunction; `Readiness::register(name)` returns a handle per watcher and `/readyz` lists which are not synced.
- `mbr-probe` is run with no `PORT` and no `--url`: it defaults to `http://127.0.0.1:8080` and says so on stderr when it fails.
- Leader lost mid-reconcile: the in-flight reconcile completes; no new reconcile starts; `is_leader()` is false and the controller stream is paused, not aborted.
- `templates/k8s/` placeholders left unreplaced: `make k8s-check` fails on any remaining `__APP__`/`__IMAGE_TAG__`/`__HOST__` token.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Crate `mbr-kube` MUST depend on `kube = "4.2"` (features `runtime`, `derive`, `client`, `rustls-tls`) and `k8s-openapi = "0.28"` with the Kubernetes version feature pinned in one place, and MUST be gated in adopters behind the workspace feature name `k8s`. Default features of `mbr-kube` itself are `client`; `controller`, `flux`, `leader`, `events`, `crd` are opt-in.
- **FR-002**: `mbr_kube::client()` MUST return `Result<kube::Client>` by `Client::try_default()`; `mbr_kube::is_in_cluster()` MUST return true when `KUBERNETES_SERVICE_HOST` is set and the service-account token file exists; `LazyClient` MUST wrap a `tokio::sync::OnceCell<Client>` with `async fn get(&self) -> Result<&Client>`.
- **FR-003**: `PodEnv { pod_name: String, pod_namespace: String, node_name: Option<String> }` MUST load from `POD_NAME`, `POD_NAMESPACE`, `NODE_NAME` via 002-config's env source, implement `Debug`, and return `Error::MissingEnv(&'static str)` naming the first missing required variable. `templates/k8s/deployment.yaml` MUST set all three from the downward API.
- **FR-004**: `watch::reflect_into<K>(api, config, readiness: ReadinessHandle) -> (Store<K>, impl Stream)` MUST start a `kube::runtime::reflector` + `watcher`, call `wait_until_synced` in a spawned task, and mark the handle ready on completion; `Readiness` from 003 MUST expose `register(name) -> ReadinessHandle` so several watchers compose and `/readyz` reports unsynced names.
- **FR-005**: `controller::run_controller(controller, reconcile, error_policy, ctx)` MUST apply `default_backoff()`, wrap each reconcile in a span `mbr_kube.reconcile` with OTel `k8s.*` attributes, log errors at `warn` with the object reference, and complete when 005's `shutdown_signal()` fires (`graceful_shutdown_on`). `controller::default_error_policy(after: Duration)` MUST return `Action::requeue(after)`.
- **FR-006**: `finalizer::ensure(api, name, finalizer) -> Result<bool>` and `finalizer::remove(api, name, finalizer) -> Result<bool>` MUST use JSON merge/patch on `metadata.finalizers`, be idempotent, return whether a change was made, and never remove finalizers they do not own. A `finalizer::reconcile_with(api, obj, finalizer, apply, cleanup)` helper MUST implement the add-on-create / cleanup-then-remove-on-delete flow.
- **FR-007**: Behind `crd`, the crate MUST provide `crd::print_yaml<K: CustomResourceExt>() -> String`, `crd::write_all(path, &[fn() -> CustomResourceDefinition])`, and a `clap` subcommand struct `CrdArgs` that an operator binary flattens as `crd`; `docs/guides/kubernetes.md` MUST document the derive conventions (`#[kube(group, version, kind, namespaced, status = ..., shortname)]`, `#[serde(default)]` on status, `JsonSchema` on all nested types, `#[schemars(...)]` for validation) and a drift test comparing committed CRD YAML with generated output.
- **FR-008**: Behind `flux`, `flux::Kustomization` and `flux::HelmRelease` MUST be `#[derive(CustomResource)]`-free hand-typed structs for `kustomize.toolkit.fluxcd.io/v1` and `helm.toolkit.fluxcd.io/v2` covering `spec.{path, sourceRef, interval, suspend}` / `spec.{chart, interval, suspend, values}` and `status.{conditions, lastAppliedRevision, observedGeneration}`, with `#[serde(flatten)] extra: BTreeMap<String, Value>`, implement `kube::Resource` via `#[kube(...)]`-free `impl Resource` or `DynamicObject` conversion, and expose `ready_condition() -> Option<&Condition>`.
- **FR-009**: Behind `leader`, `LeaderElection::new(client, lease_name, pod_env).lease_duration(d).renew_deadline(d).retry_period(d)` MUST implement `coordination.k8s.io/v1 Lease` acquisition, expose `is_leader() -> bool`, `changes() -> watch::Receiver<bool>`, and `run_controller` MUST accept `.when_leader(&election)` to pause the stream while not leading. Default is off, and the guide MUST state that `replicas: 1` + `Recreate` is the norm and when to opt in.
- **FR-010**: Behind `events`, `Events::new(client, reporting_controller)` MUST wrap `kube::runtime::events::Recorder` with `reportingInstance = PodEnv::pod_name` when available, and provide `normal(obj_ref, reason, note)` and `warning(obj_ref, reason, note)`; failures to publish MUST be logged at `debug` and never propagate.
- **FR-011**: `mbr-kube` errors MUST be a `#[non_exhaustive]` `thiserror` enum `Error { Kube(kube::Error), MissingEnv(&'static str), NotSynced(String), LeaseLost, Serde(serde_json::Error) }` with `Result<T>` alias; `#![forbid(unsafe_code)]`.
- **FR-012**: `mbr-kube` MUST export `testkit` with `mock_client(handler)` built on `tower_test::mock` and `mock_api_server` scripting list/watch responses so FR-004–FR-006 are unit-testable offline; `kind`-backed tests MUST sit behind the `integration` feature and `#[ignore]`.
- **FR-013**: `apps/mbr-probe` MUST be a binary with subcommands `live` (GET `/healthz`) and `ready` (GET `/readyz`), flags `--url` (overrides), `--port` / `PORT` (default 8080), `--host` (default `127.0.0.1`), `--timeout` (default `2s`), exit 0 on 2xx, 1 otherwise, no output on success, status line or error on stderr on failure, built for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`, with no TLS and no async runtime beyond a blocking `std::net` client, and MUST be included in `templates/Dockerfile` as a copyable stage.
- **FR-014**: `templates/k8s/` MUST contain `kustomization.yaml`, `deployment.yaml`, `service.yaml`, `httproute.yaml`, `secrets/__APP__.sops.env.example` and `README.md`, using placeholders `__APP__`, `__NAMESPACE__`, `__IMAGE__`, `__IMAGE_TAG__`, `__HOST__`, and matching fluxified conventions exactly: `imagePullSecrets: [{name: docker-hub-pull-secret}]`, security context per US1 scenario 2, `PORT` env, downward-API `POD_NAME`/`POD_NAMESPACE`/`NODE_NAME`, `envFrom.secretRef` of the generated secret, resources requests/limits placeholders, `strategy: {type: Recreate}`, liveness `httpGet /healthz` `periodSeconds: 30`, readiness `httpGet /readyz` `periodSeconds: 10`, `HTTPRoute` `parentRefs: [{name: shared-gateway, namespace: ingress}]`, `external-dns.alpha.kubernetes.io/hostname: __HOST__`, `secretGenerator` with `envs: [secrets/__APP__.sops.env]` and `generatorOptions.disableNameSuffixHash: true`, literal image tag with a comment that tags are bumped by hand.
- **FR-015**: A Makefile target `k8s-check` MUST run `kustomize build templates/k8s | kubeconform -strict` with Gateway API schemas and fail if any `__PLACEHOLDER__` remains after rendering with the example values; CI MUST run it.
- **FR-016**: `docs/guides/kubernetes.md` MUST cover: deploying with the template into `fluxified` step by step (copy, replace, SOPS encrypt, commit, Flux reconcile), probe contract (`/healthz` liveness, `/readyz` readiness, `PORT`), downward-API env, `mbr-probe` in Dockerfiles, writing a controller with `run_controller` and finalizers, CRD generation and drift test, reading Flux CRs, and when to enable leader election.
- **FR-017**: `apps/example-service` MUST adopt `PodEnv` (optional, logged at startup when present) and expose readiness through 003's `Readiness` so US1 can observe `/readyz` flip in-cluster; an `examples/controller.rs` in `mbr-kube` MUST show `run_controller` + finalizers + `crd` subcommand end to end and compile in CI.
- **FR-018**: `llms.md` for `mbr-kube` and `apps/mbr-probe` MUST exist with the six mandated sections (001 FR-010).

### Key Entities

- **PodEnv**: the pod's downward-API identity (`pod_name`, `pod_namespace`, `node_name`); read once at startup; never secret.
- **ReadinessHandle**: a named registration on 003's `Readiness` that a watcher marks ready after `wait_until_synced`; readiness is the conjunction of all handles.
- **Controller run**: `Controller` + `reconcile` + `error_policy` + shared `ctx`, wrapped with backoff, tracing, optional leader gate and shutdown.
- **Finalizer**: a string owned by one controller; ensured on create, removed after successful cleanup; foreign finalizers are opaque.
- **Flux CR**: minimal typed view of `Kustomization`/`HelmRelease` for reading status; not for writing.
- **Lease election**: optional `coordination.k8s.io/v1 Lease` holder state with `is_leader()` and a change channel.
- **Template**: `templates/k8s/*` with `__PLACEHOLDER__` tokens, validated by `make k8s-check`.
- **Probe binary**: `apps/mbr-probe`, static, exit-code-only healthcheck for distroless images.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: `apps/example-service` deploys into a `kind` cluster from `templates/k8s/` with only placeholder substitution and reaches Ready; the rendered `Deployment` differs from fluxified's bopomofo overlay only in name, image, host and resources.
- **SC-002**: Migrating `k8s-reaper` and the meilisearch operator onto `mbr-kube` removes their client bootstrap, reflector sync, finalizer and health-wiring code with a diff that only deletes lines outside `Cargo.toml` and `main.rs` imports.
- **SC-003**: `/readyz` is never 200 before every registered watcher has synced, verified by the offline mock test and the `integration` test.
- **SC-004**: `mbr-probe` is under 2 MiB, exits within `--timeout`, and replaces every `curl`-based or missing container healthcheck in the sibling Dockerfiles.
- **SC-005**: `cargo test -p mbr-kube --all-features` passes offline; `cargo build -p mbr-kube --no-default-features` compiles with no `kube::runtime` symbols linked.
- **SC-006**: `make k8s-check` passes in CI and fails on a single security-context field removed from the template.

## Assumptions

- Target clusters run Kubernetes 1.33 with Gateway API v1 and Cilium; `k8s-openapi` is pinned to the matching version feature, and the `kind` integration tests use the same minor.
- `fluxified` conventions in research §1 are authoritative; if `fluxified` changes (e.g. gateway name), the template is updated here first and sibling repos re-copy.
- Leader election is specified but expected to stay disabled in every current deployment.
- `mbr-probe` speaks plain HTTP to localhost only; TLS between the probe and the service is out of scope.
- CRD conversion webhooks and admission webhooks are out of scope; none exist in the sibling repos.
- `Readiness` with named handles is delivered by 003; this spec adds the watcher integration only. Decision: `/readyz` lists the unsynced watcher names in its 503 reason line (they are resource kinds, not secrets) because that is what an operator needs when a pod never becomes ready.
