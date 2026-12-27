# Kubernetes

Every mbround18 service ships to the cluster the same way: a Flux overlay in `fluxified`
built from [`templates/k8s`](../../templates/k8s). This guide covers deploying with that
template, the probe contract it relies on, and the `mbr-kube` crate for services that talk to
the API server. API-level wiring is in [`crates/mbr-kube/llms.md`](../../crates/mbr-kube/llms.md).

- [Deploying with the template](#deploying-with-the-template)
- [Downward-API env and client bootstrap](#downward-api-env-and-client-bootstrap)
- [Probe contract](#probe-contract)
- [`mbr-probe` in Dockerfiles](#mbr-probe-in-dockerfiles)
- [Writing a controller](#writing-a-controller)
- [CRD generation](#crd-generation)
- [When to enable leader election](#when-to-enable-leader-election)
- [Reading Flux state](#reading-flux-state)
- [Emitting events](#emitting-events)

| Feature of `mbr-kube` | Adds |
|---|---|
| (none) | `PodEnv`, `Error` |
| `client` (default) | `client()`, `KubeClient::builder()`, `LazyClient`, `is_in_cluster()` |
| `controller` | `watch::reflect_into`, `controller::ControllerRun`, `finalizer` |
| `crd` | `crd::print_yaml`, `crd::write_all`, `crd::CrdArgs` |
| `leader` | `lease::LeaderElection`, `ControllerRun::when_leader` |
| `flux` | `flux::{Kustomization, HelmRelease, FluxObject}` |
| `events` | `recorder::Events` |
| `testkit` | `testkit::{MockApiServer, mock_client}` |

## Deploying with the template

The template uses five placeholders:

| Placeholder | Example | Used in |
|---|---|---|
| `__APP__` | `example-service` | every file; also names the Secret `__APP__-env` and the SOPS env file |
| `__NAMESPACE__` | `example` | `kustomization.yaml` |
| `__IMAGE__` | `mbround18/example-service` | `deployment.yaml` |
| `__IMAGE_TAG__` | `sha-1a2b3c4` | `deployment.yaml` |
| `__HOST__` | `example.boop.ninja` | `httproute.yaml`, `service.yaml` (external-dns annotation) |

1. **Copy.** Copy `templates/k8s/` to `fluxified/overlays/applications/<app>/`.
2. **Replace.** Replace every placeholder in `kustomization.yaml`, `deployment.yaml`,
   `service.yaml` and `httproute.yaml`. Nothing named `__…__` may survive. Run
   `kubectl kustomize overlays/applications/<app> | grep __` to check.
3. **Write the secrets.** Rename `secrets/__APP__.sops.env.example` to
   `secrets/<app>.sops.env` and fill in the values. `kustomization.yaml`'s `secretGenerator`
   turns this file into the Secret `<app>-env`, which `deployment.yaml` loads with `envFrom`.
4. **Encrypt.** From the `fluxified` root run
   `sops --encrypt --in-place overlays/applications/<app>/secrets/<app>.sops.env`. The
   recipients come from `fluxified/.sops.yaml`. Never commit the file unencrypted.
5. **Register.** Add `<app>` to `resources` in `overlays/applications/kustomization.yaml`.
6. **Commit and reconcile.** Commit and push `fluxified`, then run
   `flux reconcile kustomization roanoke --with-source`.
   `kubectl -n <namespace> rollout status deploy/<app>` returns once `/readyz` answers 200.

The template deliberately leaves out several things. Add them in the overlay when the app
needs them:

- the `Namespace`
- the image pull-secret ExternalSecret trio
- databases and their PVCs

[`templates/k8s/README.md`](../../templates/k8s/README.md) lists the same omissions.

### What the template enforces

`deployment.yaml` runs the container hardened:

- non-root user 65532
- `readOnlyRootFilesystem`
- no privilege escalation
- every capability dropped
- `seccompProfile: RuntimeDefault`
- a `/tmp` `emptyDir`, so temporary files still work

It uses the `Recreate` strategy. `make k8s-check` renders the template with example values,
fails if a placeholder survives or if any of those hardening lines are removed, and validates
the output with kubeconform, against the schemas in `templates/k8s-schemas`. CI runs the check on every push. Locally, kubeconform is skipped
when it isn't installed.

`make kind-integration` deploys the rendered template to a throwaway kind cluster
(`mbr-shared-it`) and waits for the Deployment to become available.

### Pod identity

`deployment.yaml` uses the Downward API to inject `POD_NAME`, `POD_NAMESPACE` and `NODE_NAME`.
`mbr_kube::PodEnv::from_env()` reads them and returns `MissingEnv` outside a pod, so
treat a missing identity as normal, not as an error.

## Downward-API env and client bootstrap

| Variable | Set by | Read by | Meaning |
|---|---|---|---|
| `KUBERNETES_SERVICE_HOST` | kubelet | `is_in_cluster()`, `client()` | With the service-account token present, selects in-cluster config |
| `KUBERNETES_SERVICE_PORT` | kubelet | `client()` | Companion to the host |
| `KUBECONFIG` | you, locally | `client()`, `KubeClient::builder()` | Path list of kubeconfig files; default `~/.kube/config` |
| `POD_NAME` | template (`fieldRef`) | `PodEnv::from_env()` | Required; empty counts as missing |
| `POD_NAMESPACE` | template (`fieldRef`) | `PodEnv::from_env()` | Required |
| `NODE_NAME` | template (`fieldRef`) | `PodEnv::from_env()` | Optional |

Pick the smallest bootstrap that fits:

- `mbr_kube::client().await?` infers config the way `kubectl` does. It does no network
  I/O, so a kubeconfig pointing at an unreachable cluster succeeds here and the first request
  fails with `Error::Kube`. Gate readiness on a real request or a synced watcher, not on this call.
- `KubeClient::builder().context("prod").namespace("team-a").finish().await?` pins a
  kubeconfig context for CLIs and local tools. With a context or a `.lookup(..)`, only the
  kubeconfig is read (no in-cluster fallback); `KUBECONFIG`, or else `HOME`, comes from the
  lookup, so tests pass a `HashMap` pointing at a fixture.
- `LazyClient` builds on first `get().await` and shares the result. It works in a `static`
  (`LazyClient::new()` is `const`). A failed init is not cached, so a service that starts
  before its kubeconfig or token is mounted recovers on the next call. Use
  `LazyClient::with_init(|| KubeClient::builder().context("dev").finish())` for a custom
  bootstrap.

```rust
static KUBE: mbr_kube::LazyClient = mbr_kube::LazyClient::new();

async fn pods() -> mbr_kube::Result<()> {
    let client = KUBE.get().await?.clone();
    let pod = mbr_kube::PodEnv::from_env().ok();
    tracing::info!(pod = ?pod.map(|p| p.pod_name), ns = client.default_namespace(), "kube ready");
    Ok(())
}
```

## Probe contract

| Probe | Path | Meaning | Template settings |
|---|---|---|---|
| liveness | `GET /healthz` | the process can answer HTTP; never runs checks | every 30 s, 2 s timeout, 3 failures |
| readiness | `GET /readyz` | every hard check passes and the server is serving | every 10 s, 2 s timeout, 3 failures |

- Both probes target the named port `http`, which is the container's `PORT` (default `8080`).
  The service binds it through `mbr-server`.
- A failing readiness check takes the pod out of the Service without restarting it. Only
  liveness restarts the pod, so a slow dependency never causes a crash loop.
- `/readyz` stays 503 until `mbr-server` has bound its listener (the `serving` flag), and
  returns to 503 when shutdown starts. In-flight requests drain before the pod exits.
- Watchers built with `mbr-kube` add their own readiness flags, so a pod is not ready until
  its caches have synced.

See [health.md](health.md) for hard and soft checks and the route aliases.

## `mbr-probe` in Dockerfiles

Distroless images have no shell and no `curl`, so a Docker `HEALTHCHECK` needs its own
binary. `apps/mbr-probe` is a static musl binary of about 650 KB with no TLS and no async
runtime. `templates/Dockerfile` builds it in a `probe` stage for the image's architecture and
copies it to `/mbr-probe`:

```dockerfile
COPY --from=probe /app/mbr-probe /mbr-probe
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD ["/mbr-probe", "live"]
```

| Command | Request | Exit |
|---|---|---|
| `mbr-probe live` | `GET /healthz` | `0` on 2xx |
| `mbr-probe ready` | `GET /readyz` | `1` on any other status (redirects included), refused connection or timeout |
| bad arguments, `https://` URL | none | `2` |

- The port is `--port`, else `$PORT`, else `8080`. When none was given and the connection
  is refused, stderr ends with `(is PORT set? defaulted to 8080)`.
- `--timeout 2s` (the default) bounds connect and read together. `--url http://host:port/path`
  overrides the host, port and path.
- stdout is never written. Failures print one line to stderr, for example
  `mbr-probe: GET http://127.0.0.1:8080/readyz -> 503 Service Unavailable`.

In Kubernetes, prefer the kubelet's `httpGet` probes (the template uses them). Use
`exec: {command: ["/mbr-probe", "ready"]}` only when the port is not reachable from the
kubelet.

To build the probe by hand, run `make probe-build`. It builds for x86_64 musl, checks that the
binary is statically linked and fails above 2 MiB. Set `PROBE_TARGET=aarch64-unknown-linux-musl
PROBE_BUILD="cargo zigbuild"` to cross-build; CI builds both architectures on native runners.

## Writing a controller

Enable `mbr-kube` with the `controller` feature. The complete program is
[`crates/mbr-kube/examples/controller.rs`](../../crates/mbr-kube/examples/controller.rs).

### Running the controller

`run_controller(controller, reconcile, error_policy, ctx)` drives a `kube::runtime::Controller`
until SIGTERM. Use `ControllerRun::new(c).shutdown_on(fut)` to supply a different shutdown
future. On shutdown:

- reconciles already in flight finish;
- no new reconcile starts;
- the call returns `Ok(())`.

`ControllerRun` also returns immediately if the shutdown signal arrives before the cache's
first sync. Plain kube would wait forever in that case.

Each reconcile runs in a `mbr_kube.reconcile` span with three fields:

- `k8s.namespace.name`
- `k8s.object.kind`
- `k8s.object.name`

A failed reconcile logs one `warn` (`reconcile failed`), sets `otel.status_code = ERROR` on the
span, and is passed to `error_policy`.

`default_error_policy(after)` requeues every failure after `after`. Use 60 s for operators and
5 s for controllers that converge quickly.

Return errors from reconcile. Never panic: a panicking reconcile is not caught.

### Finalizers

Use a finalizer when deleting the object must also clean up something outside the cluster or
in another namespace. Name the finalizer after the single controller that owns it, for
example `meilisearch.mbround18.dev/cleanup`.

`finalizer::reconcile_with(api, obj, FINALIZER, apply, cleanup)` handles the four cases:

| Object state | What happens |
|---|---|
| finalizer missing, not deleting | the finalizer is added; the change triggers the next reconcile |
| finalizer present, not deleting | `apply(obj)` runs |
| deleting, finalizer present | `cleanup(obj)` runs, then the finalizer is removed. If cleanup fails, the finalizer stays and cleanup is retried. |
| deleting, finalizer gone | nothing; the reconcile waits for the next change |

`finalizer::ensure` and `finalizer::remove` do the same patching by hand:

- They are idempotent.
- They never touch other controllers' finalizers.
- They send the observed `resourceVersion`, so a concurrent edit gets a 409 rather than
  silently losing a finalizer.
- `ensure` does nothing on an object that is already being deleted.

### Gating readiness on the cache

1. Declare one readiness flag per watched kind:
   `let readiness = Readiness::flags(&["configmaps"]);`
2. Add it to the probe routes with `HealthChecks` and `ReadinessCheck::new("sync", readiness.clone())`.
3. Call `watch::reflect_into(api, cfg, &readiness, "configmaps")`. Keep polling the returned
   stream: the store fills only while the stream is polled.

`/readyz` returns 503 with `not configmaps` until the first full list completes. It stays 200
through later re-lists. Listing errors are retried with kube's default backoff, and each
attempt logs one `warn` (`watch failed`). An RBAC denial therefore shows up as a pod that never
becomes ready plus a steady stream of 403 warnings.

Dropping the stream stops the background task that waits for the sync.

## CRD generation

Derive the CRD from the Rust type with the `crd` feature and ship it from the binary, so the
schema in the cluster can never disagree with the code that reads it:

```rust
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[kube(group = "mbround18.dev", version = "v1alpha1", kind = "ExampleCr", namespaced,
       status = "ExampleCrStatus", shortname = "excr")]
#[serde(rename_all = "camelCase")]
pub struct ExampleCrSpec {
    pub message: String,
    #[serde(default = "one")]
    #[schemars(range(min = 1, max = 10))]
    pub replicas: i32,
}
```

- Put `JsonSchema` on every nested type. Use `#[schemars(...)]` for validation that the API
  server should enforce. Put `#[serde(default)]` on the status type so a fresh object
  deserialises.
- Give the binary a `crd` subcommand with `mbr_kube::crd::CrdArgs`.
  `args.run(&[ExampleCr::crd])` prints YAML (documents separated by `---`). `--out DIR` writes
  `DIR/<plural>.<group>.yaml` instead. The example in
  [`crates/mbr-kube/examples/controller.rs`](../../crates/mbr-kube/examples/controller.rs) does
  this.
- Commit the output and add a drift test that compares it with `crd::print_yaml::<T>()` byte
  for byte, as [`tests/crd_drift.rs`](../../crates/mbr-kube/tests/crd_drift.rs) does. Share the
  type with the test through `#[path]`. A schema change then fails CI until the YAML is
  regenerated:

  ```sh
  cargo run -p mbr-kube --example controller --features controller,crd -- crd --out crates/mbr-kube/examples/crds
  ```
- In `fluxified`, CRDs go in their own Kustomization ahead of the app (`dependsOn`), so the type
  exists before the first custom resource is applied.

## When to enable leader election

The norm for a controller is `replicas: 1` with `strategy: {type: Recreate}`: Kubernetes never
runs two copies, so there is nothing to elect. Turn on the `leader` feature only when two pods
can overlap, for example with `RollingUpdate` (zero-downtime rollouts) or more than one
replica for faster failover.

```rust
use mbr_kube::{PodEnv, controller::ControllerRun, lease::LeaderElection};

let election = LeaderElection::new(client.clone(), "example-controller", PodEnv::from_env()?);
let run = ControllerRun::new(controller)
    .when_leader(&election)
    .run(reconcile, error_policy, ctx);
tokio::select! {
    lost = election.run() => lost?,  // Err(LeaseLost): exit and let the pod restart
    done = run => done?,
}
```

- The algorithm is client-go's, with its defaults: `lease_duration` 15 s, `renew_deadline` 10 s,
  `retry_period` 2 s. A failover takes up to `lease_duration` plus one `retry_period`.
- Expiry is measured on the candidate's own clock, from when it first saw the current Lease
  record. The holder's `renewTime` is never compared with the local clock, so node clock skew
  does not cause two leaders.
- `when_leader` keeps the watch running, so a new leader starts with a warm cache. It only holds
  back reconciles. One already running when leadership is lost finishes.
- A replica that loses the Lease returns `Err(LeaseLost)` from `run()`. Exit rather than
  campaigning again, so the restarted pod starts clean.
- The Lease is not released on shutdown, so a rollout waits up to `lease_duration` for the
  next leader.

RBAC for the service account, in the pod's namespace:

```yaml
- apiGroups: ["coordination.k8s.io"]
  resources: ["leases"]
  verbs: ["get", "create", "update"]
```

## Reading Flux state

The `flux` feature adds read-only views of Flux's `Kustomization`
(`kustomize.toolkit.fluxcd.io/v1`) and `HelmRelease` (`helm.toolkit.fluxcd.io/v2`). They work
with `kube::Api` like any built-in type. No CRD is generated for them because Flux owns these
resources.

```rust
use kube::Api;
use mbr_kube::flux::{FluxObject, Kustomization};

let ks = Api::<Kustomization>::namespaced(client, "flux-system").get("roanoke").await?;
if !ks.is_ready() {
    let why = ks.ready_condition().map(|c| c.message.clone()).unwrap_or_default();
    tracing::warn!(%why, "cluster config not reconciled yet");
}
let revision = ks.status.as_ref().and_then(|s| s.last_applied_revision.as_deref());
```

- The typed fields are the ones services act on: `path`, `sourceRef`, `interval`, `suspend`,
  and the `HelmRelease` `chart` and `values`. Status types `conditions`, `lastAppliedRevision`
  and `observedGeneration`. Every other field lands in `extra`, so it survives a round trip.
- `is_ready()` means `Ready=True` for the current generation. A `Ready=True` whose
  `observedGeneration` is older than `metadata.generation` counts as not ready, because Flux has
  not caught up with the spec change yet.
- The service account needs `get`/`list` on `kustomizations.kustomize.toolkit.fluxcd.io` or
  `helmreleases.helm.toolkit.fluxcd.io`. The template grants neither by default.

## Emitting events

The `events` feature adds `recorder::Events`, which writes `events.k8s.io/v1` Events that show up
in `kubectl describe` and `kubectl events`.

```rust
use mbr_kube::recorder::Events;

let events = Events::new(client, "example-controller"); // reportingInstance = $POD_NAME
events.normal(&obj.object_ref(&()), "Reconciled", "applied 3 children").await;
events.warning(&obj.object_ref(&()), "ReconcileFailed", err.to_string()).await;
```

- Events are diagnostics, not control flow. A failed publish (RBAC, API down) is logged at
  `debug` as `kubernetes event not published` and dropped, so `normal` and `warning` return
  nothing.
- `reportingInstance` is `POD_NAME` when `PodEnv` resolves, otherwise kube falls back to the
  controller name. `Events::from_lookup(client, controller, &lookup)` reads it from a test
  lookup, and `Events::with_instance` sets it explicitly.
- Use `PascalCase` reasons: `Reconciled`, `ReconcileFailed`, `FinalizerAdded`, `Cleanup`. The
  Event's `action` is the reason. A repeat of the same event becomes a series (a PATCH that
  bumps the count) rather than a new object.
- RBAC: `create` and `patch` on `events.events.k8s.io`.
- Never put secrets in a note. Event objects are readable by anyone who can `get` events in the
  namespace.
