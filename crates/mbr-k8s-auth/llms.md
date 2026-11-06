## Purpose
Kubernetes-side credentials for services that run in a pod: `TokenCell` / `ServiceAccountToken` re-read the projected service-account token at `/var/run/secrets/kubernetes.io/serviceaccount/token` every 60 s without a restart (`bearer()` for `Authorization`), `ImpersonationLayer` adds `Impersonate-User` / `Impersonate-Group` headers to API-server requests from an `mbr-auth-core` `Identity` (`ImpersonationConfig { user_from, group_prefix, extra_groups }`) or fails closed when no identity is present, and `get_secret_key(lookup, "NAME")` loads a 32-byte key from `NAME` (hex) or `NAME_FILE` (raw or hex, mode must be 0600 or stricter).

## When not to use
- Do not use for user login or sessions; this crate holds the identity the service presents *to* Kubernetes, not the one users present to the service.
- Do not read the SA token once at startup with `std::fs::read`; bound projected tokens rotate and the old one expires.
- Do not grant the service's ServiceAccount broad RBAC and skip impersonation; the point of `ImpersonationLayer` is that the API server authorises the *user's* identity.
- Do not depend on `kube` from here; the crate exposes a tower layer so any kube-rs version plugs in.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `<NAME>`, `<NAME>_FILE` | required by `get_secret_key` | 64 hex chars, or a file of raw 32 bytes / 64 hex chars; group/world access is refused |
| `KUBERNETES_SERVICE_HOST` | set by the kubelet | Not read here; `kube::Config::infer()` uses it |

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_core::Identity;
use mbr_k8s_auth::{ImpersonationConfig, ImpersonationLayer, ServiceAccountToken};
use mbr_testkit::{Clock, SystemClock};

fn k8s_for(identity: &Identity) -> Result<ImpersonationLayer, mbr_k8s_auth::K8sAuthError> {
    let cfg = ImpersonationConfig { group_prefix: "mbr:".into(), ..Default::default() };
    ImpersonationLayer::for_identity(&cfg, Some(identity))   // Impersonate-User: issuer#subject, Impersonate-Group: mbr:admin …
}

fn sa_token() -> Result<ServiceAccountToken, mbr_k8s_auth::K8sAuthError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let token = ServiceAccountToken::projected(clock)?;       // Io{NotFound} outside a pod: token.is_missing()
    let _header = token.bearer()?;                            // fresh value every call, re-read every 60 s
    Ok(token)
}
// kube-rs: ClientBuilder::try_from(config)?.with_layer(&layer).build()
```
`ImpersonationLayer::fail_closed()` rejects every request that carries no `Impersonation` extension, so a missing identity never degrades to the controller's own permissions.

## Test adapter
`TokenCell::new(path, interval, FakeClock)` over a `tempfile` lets `tests/token_cell.rs` rewrite the file and advance the clock to prove the re-read; `secret_key_from_file` tests set modes with `std::os::unix::fs::PermissionsExt`. `ImpersonationLayer` is tested with `tower::service_fn` capturing the outgoing `http::Request` headers; no cluster is needed.
