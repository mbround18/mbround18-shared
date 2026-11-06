## Purpose
Kubernetes glue for mbr services. `client()` infers a `kube::Client` the way `kubectl` does (in-cluster config in a pod, `KUBECONFIG` / `~/.kube/config` elsewhere) after installing `ring` as the rustls provider; `is_in_cluster()` answers "am I in a pod" from `KUBERNETES_SERVICE_HOST` plus the service-account token; `PodEnv::from_env()` reads the Downward API identity (`POD_NAME`, `POD_NAMESPACE`, optional `NODE_NAME`). `testkit::MockApiServer` scripts list/watch/patch responses so controller code is tested offline. Watch-backed readiness, controllers, finalizers, CRD output, Flux status, leader election and an event recorder land behind their features as spec 009 progresses.

## When not to use
- Do not use for the service's own credentials or user impersonation; that is `mbr-k8s-auth`, which has no kube dependency.
- Do not pull it in just for `PodEnv`; it is fine, but use `default-features = false` so no Kubernetes crates are compiled.
- Do not enable a `k8s-openapi` version feature in a library; only binaries choose one (this workspace sets `K8S_OPENAPI_ENABLED_VERSION` in `.cargo/config.toml`).
- Do not call the API server from a readiness probe; readiness should come from watch state, not live requests.

## Features
- `client` (default): `client()`, `is_in_cluster()`, `is_in_cluster_with()`, and the `Error::Kube` variant. Without it the crate is `PodEnv` plus `Error`.
- `controller`: watch-backed readiness and controller runner over `kube::runtime` (in progress).
- `crd`: CRD YAML output and a `--print-crds` clap group (in progress).
- `flux`: typed `Kustomization` / `HelmRelease` views (in progress).
- `leader`: Lease-based leader election (in progress).
- `events`: Kubernetes Event recorder (in progress).
- `testkit`: `mock_client(handler)` and `MockApiServer` with a `PatchLog`.
- `integration`: tests against a real cluster (`make test-integration`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `KUBERNETES_SERVICE_HOST` | set by the kubelet | With the SA token, makes `is_in_cluster()` true |
| `KUBECONFIG` | `~/.kube/config` | Out-of-cluster config for `client()` |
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
```

## Test adapter
`testkit::MockApiServer::new().list(items).watch(events).expect_patch(path, |body| ...).status(code).client()` returns a `kube::Client` and a `PatchLog`; each request kind has its own queue, PATCH bodies are merge-applied to the last-seen object, and watches stay open once their events are sent. `mock_client(|req| async { response })` answers every request from a closure. `PodEnv::from_lookup(&HashMap)` and `is_in_cluster_with(&lookup, &MemFs)` take the `mbr-config` seams, so no test touches the process environment or the filesystem.
