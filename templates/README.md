# Templates

Copy into a service repository; replace the one placeholder in each.

| File | Placeholder | Notes |
|---|---|---|
| `Dockerfile` | `--build-arg BIN=<your-binary>` | cargo-chef cook + distroless `cc-debian13:nonroot`, uid 65532, `PORT=8080`. No HEALTHCHECK: Kubernetes probes own liveness (`mbr-probe`, feature 009, if you need an exec probe). |
| `ci.yml` | `BIN=your-service` | Same jobs as this repo's CI, mostly through [paws](https://github.com/mbround18/paws); `make templates-check` keeps them identical. Needs the Makefile targets in `specs/001-workspace-foundation/contracts/makefile-targets.md`. |
| `k8s/` | arrives with feature 009 | Deployment, Service, HTTPRoute, Kustomization for fluxified. |
