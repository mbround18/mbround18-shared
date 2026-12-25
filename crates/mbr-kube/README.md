# mbr-kube

Kubernetes glue for mbr services: a `kube::Client` inferred the way `kubectl` does, the pod's
Downward API identity, and an offline mock API server for tests. Controllers, watch-backed
readiness, finalizers, CRD output, Flux status and leader election are being added behind
features (spec 009).

```toml
[dependencies]
mbr-kube = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3" }
```

## What is in the box

- `client()`: in-cluster config in a pod, `KUBECONFIG` / `~/.kube/config` elsewhere. Installs
  aws-lc-rs as the rustls provider first and logs `kubernetes client ready` with `in_cluster`.
- `KubeClient::builder().context("prod").namespace("ns").finish()`: pin a kubeconfig context.
- `LazyClient`: built on first `get()`, usable in a `static`; failed inits are retried.
- `is_in_cluster()` / `is_in_cluster_with(lookup, files)`: `KUBERNETES_SERVICE_HOST` set and the
  service-account token present.
- `PodEnv::from_env()`: `POD_NAME`, `POD_NAMESPACE` (required, empty counts as missing) and
  `NODE_NAME` (optional), as set by `templates/k8s/deployment.yaml`.
- `flux` feature: `Kustomization` / `HelmRelease` views with `is_ready()`.
- `events` feature: `Events` recorder; failed publishes never reach the caller.
- `leader` feature: `LeaderElection` over a Lease and `ControllerRun::when_leader`; off by
  default because `replicas: 1` + `Recreate` needs no election.
- `testkit` feature: `MockApiServer` and `mock_client` for offline tests.

`default-features = false` leaves only `PodEnv` and `Error`, with no Kubernetes dependencies.

Library crates never pick a `k8s-openapi` version feature. Binaries enable one (for example
`k8s-openapi = { version = "0.29", features = ["v1_33"] }`) or set `K8S_OPENAPI_ENABLED_VERSION`.

## Environment

| Variable | Set by | Required | Meaning |
|---|---|---|---|
| `KUBERNETES_SERVICE_HOST` | kubelet | no | With the SA token, selects in-cluster config |
| `KUBERNETES_SERVICE_PORT` | kubelet | no | Companion to the host |
| `KUBECONFIG` | you | no | Kubeconfig path list; default `~/.kube/config` |
| `POD_NAME` | template | for `PodEnv` | Downward API `metadata.name` |
| `POD_NAMESPACE` | template | for `PodEnv` | Downward API `metadata.namespace` |
| `NODE_NAME` | template | no | Downward API `spec.nodeName` |

See [`llms.md`](llms.md) for the wiring example and `docs/guides/kubernetes.md` for deployment.
