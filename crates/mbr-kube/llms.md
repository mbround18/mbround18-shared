## Purpose
Kubernetes glue for mbr services. `client()` infers a `kube::Client` the way `kubectl` does (in-cluster config in a pod, `KUBECONFIG` / `~/.kube/config` elsewhere) after installing `ring` as the rustls provider; `is_in_cluster()` answers "am I in a pod" from `KUBERNETES_SERVICE_HOST` plus the service-account token; `PodEnv::from_env()` reads the Downward API identity (`POD_NAME`, `POD_NAMESPACE`, optional `NODE_NAME`). `testkit::MockApiServer` scripts list/watch/patch responses so controller code is tested offline. Watch-backed readiness, controllers, finalizers, CRD output, Flux status, leader election and an event recorder land behind their features as spec 009 progresses.

## When not to use
- Do not use for the service's own credentials or user impersonation; that is `mbr-k8s-auth`, which has no kube dependency.
- Do not pull it in just for `PodEnv`; it is fine, but use `default-features = false` so no Kubernetes crates are compiled.
- Do not enable a `k8s-openapi` version feature in a library; only binaries choose one (this workspace sets `K8S_OPENAPI_ENABLED_VERSION` in `.cargo/config.toml`).
- Do not call the API server from a readiness probe; readiness should come from watch state, not live requests.

## Features
- `client` (default): `client()`, `is_in_cluster()`, `is_in_cluster_with()`, `KubeClient::builder()` (`.context()`, `.namespace()`, `.lookup()`, `.finish()`), `LazyClient` (const `new()`, `with_init(f)`, `get()`; a failed init is retried), and the `Error::Kube` variant. Without it the crate is `PodEnv` plus `Error`.
- `controller`: `watch::reflect_into` (a reflector that sets a 003 `Readiness` flag after its first full list), `controller::run_controller` / `ControllerRun` (reconcile span, one `warn` per failure, graceful shutdown on SIGTERM), `default_error_policy`, and `finalizer::{ensure, remove, reconcile_with}`.
- `crd`: `crd::print_yaml::<K: CustomResourceExt>()`, `crd::write_all(dir, &[K::crd])` (writes `<plural>.<group>.yaml`), and `crd::CrdArgs` (`--out DIR`, else stdout) for a binary's `crd` subcommand. Pair it with a drift test that compares committed YAML with `print_yaml` byte for byte.
- `flux`: `flux::{Kustomization, HelmRelease}` (kube `Resource`s for `Api<T>`), `FluxStatus`, `SourceRef`, and the `FluxObject` trait (`ready_condition()`, `is_ready()`: `Ready=True` for the current generation). Untyped fields are kept in `extra`.
- `leader`: `lease::LeaderElection::new(client, lease_name, PodEnv)` (client-go defaults 15 s / 10 s / 2 s; `.lease_duration()`, `.renew_deadline()`, `.retry_period()`, `.clock()`), `is_leader()`, `changes()`, `run()` returning `Err(Error::LeaseLost)`, and `ControllerRun::when_leader(&election)`. `ControllerRun::gate_on(watch::Receiver<bool>)` is available without the feature.
- `events`: `recorder::Events` (`new(client, controller)` takes `reportingInstance` from `POD_NAME`; `from_lookup`, `with_instance`; `normal` / `warning(&ObjectReference, reason, note)`). A failed publish is logged at `debug` and never returned.
- `testkit`: `mock_client(handler)` and `MockApiServer` with a `PatchLog`.
- `integration`: tests against a throwaway kind cluster (`make kind-integration`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `KUBERNETES_SERVICE_HOST` | set by the kubelet | With the SA token, makes `is_in_cluster()` true |
| `KUBECONFIG` | `~/.kube/config` | Out-of-cluster config for `client()` and `KubeClient::builder()` (the builder reads it, and `HOME`, through its `Lookup`) |
| `POD_NAME` | required by `PodEnv` | Downward API `metadata.name`; empty counts as missing |
| `POD_NAMESPACE` | required by `PodEnv` | Downward API `metadata.namespace` |
| `NODE_NAME` | unset | Downward API `spec.nodeName`; `None` when unset |

## Wiring example
```rust
use mbr_kube::{PodEnv, client};

async fn boot() -> mbr_kube::Result<()> {
    let kube = client().await?;                 // logs `kubernetes client ready` with in_cluster
    match PodEnv::from_env() {
        Ok(pod) => tracing::info!(pod = %pod.pod_name, ns = %pod.pod_namespace, "running in a pod"),
        Err(e) => tracing::debug!(error = %e, "no pod identity"),   // local runs: not an error
    }
    let _version = kube.apiserver_version().await?;
    Ok(())
}

// feature "controller": readiness waits for the cache; finalizer guards cleanup.
async fn operate(api: kube::Api<ConfigMap>) -> mbr_kube::Result<()> {
    let readiness = mbr_health::Readiness::flags(&["configmaps"]);   // mount via HealthRoutes
    let w = mbr_kube::watch::reflect_into(api.clone(), watcher::Config::default(), &readiness, "configmaps");
    tokio::spawn(w.stream.for_each(|_| async {}));               // keep polling or it never syncs
    let reconcile = |cm: Arc<ConfigMap>, api: Arc<kube::Api<ConfigMap>>| async move {
        mbr_kube::finalizer::reconcile_with(&api, cm, "demo.mbround18.dev/cleanup",
            |_| async { Ok::<_, MyError>(Action::requeue(Duration::from_secs(300))) },
            |_| async { Ok(Action::await_change()) }).await
    };
    let ctrl = Controller::new(api.clone(), watcher::Config::default());
    mbr_kube::controller::run_controller(ctrl, reconcile,
        mbr_kube::controller::default_error_policy(Duration::from_secs(60)), Arc::new(api)).await
}
```

Opt-in extras (features `crd`, `leader`, `flux`, `events`):

```rust
// crd: `my-operator crd --out deploy/crds`
#[derive(clap::Subcommand)] enum Cmd { Run, Crd(mbr_kube::crd::CrdArgs) }
// Cmd::Crd(args) => args.run(&[MyCr::crd])?,

// leader: only reconcile while holding the Lease; exit when it is lost.
let election = mbr_kube::lease::LeaderElection::new(client.clone(), "my-operator", PodEnv::from_env()?);
let run = ControllerRun::new(ctrl).when_leader(&election).run(reconcile, policy, ctx);
tokio::select! { lost = election.run() => lost?, done = run => done? }

// flux + events
use mbr_kube::flux::{FluxObject, Kustomization};
let ks = Api::<Kustomization>::namespaced(client.clone(), "flux-system").get("roanoke").await?;
let events = mbr_kube::recorder::Events::new(client, "my-operator");
if !ks.is_ready() { events.warning(&obj_ref, "ConfigNotReady", "roanoke not reconciled").await; }
```

## Test adapter
`testkit::MockApiServer::new().list(items).watch(events).expect_patch(path, |body| ...).status(code).client()` returns a `kube::Client` and a `PatchLog`; each request kind has its own queue, PATCH bodies are merge-applied to the last-seen object, and watches stay open once their events are sent. `mock_client(|req| async { response })` answers every request from a closure. `PodEnv::from_lookup(&HashMap)` and `is_in_cluster_with(&lookup, &MemFs)` take the `mbr-config` seams, so no test touches the process environment or the filesystem. `LeaderElection::clock(Arc::new(FakeClock))` and the single-step `try_acquire_or_renew()` drive election without sleeping; `ControllerRun::gate_on(watch::Receiver<bool>)` flips leadership by hand. `Events::from_lookup` and `Events::with_instance` set the reporting instance without the process env.
