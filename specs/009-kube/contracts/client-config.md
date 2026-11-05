# Contract: client configuration and environment

Stable names read by `mbr-kube`. All lookups go through 002 `mbr_config::Lookup`, so tests inject a `HashMap`.

## Environment variables

| Variable | Read by | Required | Meaning |
|---|---|---|---|
| `KUBERNETES_SERVICE_HOST` | `is_in_cluster()`, `client()` (via kube `Config::infer`) | no | Set by the kubelet in every pod; with the token file present, selects in-cluster config. |
| `KUBERNETES_SERVICE_PORT` | kube `Config::incluster_env` | no | Companion to the above. |
| `KUBECONFIG` | kube `Config::infer` fallback | no | Path list of kubeconfig files; default `~/.kube/config`. |
| `POD_NAME` | `PodEnv::from_env` | yes | Downward API `metadata.name`. |
| `POD_NAMESPACE` | `PodEnv::from_env` | yes | Downward API `metadata.namespace`. |
| `NODE_NAME` | `PodEnv::from_env` | no | Downward API `spec.nodeName`; `None` when unset. |
| `PORT` | `mbr-probe` | no | Probe target port, default `8080` (same variable the service reads via 002 `ListenArgs`). |

Files: `/var/run/secrets/kubernetes.io/serviceaccount/token` must exist for `is_in_cluster()` to return `true`; read through 002 `FileReader` (existence only, contents never loaded by this crate).

## Resolution rules

1. `client()` = `kube::Client::try_default()`: in-cluster (env + token + CA) first, kubeconfig second. The call is lazy: no network until the first request. A kubeconfig pointing at an unreachable cluster therefore succeeds here and fails later with `Error::Kube`.
2. `is_in_cluster()` is `KUBERNETES_SERVICE_HOST` non-empty **and** token file exists. It never performs I/O beyond `exists()`.
3. `KubeClient::builder().context(c).namespace(ns).finish()` forces `Config::from_kubeconfig(&KubeConfigOptions { context, ..})`; without `.context()` it behaves exactly like `client()`.
4. `LazyClient::get()` runs `client()` at most once successfully; a failure is returned to the caller and the next `get()` retries.
5. `PodEnv::from_env()` returns `Error::MissingEnv("POD_NAME")` before `Error::MissingEnv("POD_NAMESPACE")`; empty strings count as missing.

## Template obligations

`templates/k8s/deployment.yaml` sets `POD_NAME`, `POD_NAMESPACE`, `NODE_NAME` via `valueFrom.fieldRef` and `PORT` as a literal, so every adopter of the template satisfies `PodEnv::from_env()` without edits.

## Logging

- `client()` logs `info!(in_cluster = %is_in_cluster(), "kubernetes client ready")` once.
- `PodEnv` is logged at `info` by `apps/example-service` when present; absence is `debug`, not an error (FR-017).
