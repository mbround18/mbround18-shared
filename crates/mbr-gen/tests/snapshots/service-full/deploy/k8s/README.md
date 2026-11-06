# Kubernetes overlay template

A copyable kustomize overlay for one mbr service in
`fluxified/overlays/applications/<app>/`: a hardened Deployment, a Service, an HTTPRoute on the
shared gateway and a SOPS-encrypted env Secret.

## Use it

1. **Copy** this directory to `fluxified/overlays/applications/<app>/`.
2. **Replace** the placeholders in every file (and rename the secrets file):

   | Placeholder | Example |
   |---|---|
   | `roanoke` | `example-service` |
   | `roanoke` | `example` |
   | `ghcr.io/OWNER/roanoke` | `mbround18/example-service` |
   | `0.1.0` | `sha-0000000` (the tag CI pushed; bumped by hand) |
   | `roanoke.example.com` | `example.boop.ninja` |

3. **Encrypt** the env file: copy `secrets/roanoke.sops.env.example` to
   `secrets/<app>.sops.env`, fill it in, then from the fluxified root run
   `sops --encrypt --in-place overlays/applications/<app>/secrets/<app>.sops.env`
   (recipients come from fluxified's `.sops.yaml`). Delete the `.example` copy.
4. **Register** the overlay: add `- ./<app>` to `overlays/applications/kustomization.yaml`.
5. **Commit** and push, then `flux reconcile kustomization roanoke --with-source`.

Before copying, `make k8s-check` in this repo renders the template with the example values,
fails on any surviving `__PLACEHOLDER__` or missing container hardening, and validates the
result with kubeconform.

## What is deliberately not here

- **The namespace.** Add a `namespace.yaml` to the overlay (as `bopomofo` does) or list it in
  fluxified's central `overlays/applications/namespaces.yaml`.
- **The `docker-hub-pull-secret`.** The Deployment references it; fluxified provides it per
  namespace through the ExternalSecret trio (`docker-hub-secretstore.yaml`,
  `docker-hub-secretstore-rbac.yaml`, `docker-hub-pull-secret-externalsecret.yaml`). Copy those
  from an existing overlay.
- **Databases and volumes.** Add a PVC or a CloudNativePG `Cluster` per app.

## What the Deployment guarantees

- Non-root (UID/GID 65532), read-only root filesystem, no privilege escalation, every
  capability dropped, `RuntimeDefault` seccomp. A writable `/tmp` `emptyDir` keeps
  `tempfile` working.
- `POD_NAME`, `POD_NAMESPACE` and `NODE_NAME` from the Downward API, so
  `mbr_kube::PodEnv::from_env()` works without edits; `PORT=8080`.
- Liveness on `/healthz` every 30 s and readiness on `/readyz` every 10 s, the routes
  `mbr-server`'s `HealthRoutes` serves.
- One replica with `Recreate`. Before scaling out with `RollingUpdate`, add `mbr-kube` leader
  election to any controller loop.

See `docs/guides/kubernetes.md` for the full walkthrough.
