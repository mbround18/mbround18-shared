# Kubernetes

Every mbround18 service ships to the cluster the same way: a Flux overlay in `fluxified`
built from [`templates/k8s`](../../templates/k8s). This guide covers deploying with that
template and the probe contract it relies on. Crate wiring for controllers and watchers is in
[`crates/mbr-kube/llms.md`](../../crates/mbr-kube/llms.md).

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
the output with kubeconform. CI runs the check on every push. Locally, kubeconform is skipped
when it isn't installed.

`make kind-integration` deploys the rendered template to a throwaway kind cluster
(`mbr-shared-it`) and waits for the Deployment to become available.

### Pod identity

`deployment.yaml` uses the Downward API to inject `POD_NAME`, `POD_NAMESPACE` and `NODE_NAME`.
`mbr_kube::PodEnv::from_env()` reads them and returns `MissingEnv` outside a pod, so
treat a missing identity as normal, not as an error.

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
