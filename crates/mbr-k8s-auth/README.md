# mbr-k8s-auth

Kubernetes identity for operator-side processes: the projected service-account token re-read on
rotation, an impersonation layer that acts as the signed-in user and fails closed, and 32-byte
secret keys read from files nobody else can read.

```toml
[dependencies]
mbr-k8s-auth = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

## What is in the box

- `TokenCell::new(path, interval, clock)`: reads a file now and again on the first `get()` after
  `interval` (default 60 s); no background task. A failed re-read keeps the last token and warns.
  `Debug` redacts the token.
- `ServiceAccountToken::projected(clock)`: the cell at
  `/var/run/secrets/kubernetes.io/serviceaccount/token`; `bearer()` gives a sensitive
  `Authorization` value.
- `ImpersonationConfig { user_from, group_prefix, extra_groups }` maps an `mbr_auth_core::Identity`
  onto `Impersonate-User` (default: `identity.user_id()`) and one `Impersonate-Group` per role,
  prefixed `mbr:` (`mbr:admin`, `mbr:user`), followed by `extra_groups`.
- `ImpersonationLayer`: a tower layer that strips any impersonation headers the caller set, marks
  its own as sensitive and, with no identity, fails the request with `K8sAuthError::NoPrincipal`
  (code `forbidden`) without touching the API server. A request can carry an `Impersonation`
  extension to override the layer's fixed identity per call.
- `get_secret_key(lookup, "MASTER_KEY")`: 64 hex characters from `MASTER_KEY` (or
  `MASTER_KEY_BASE64`), or the raw 32 bytes / hex from the file named by `MASTER_KEY_FILE`. Files
  must be regular and have no group or other bits (`defaultMode: 0400` on the Secret volume), or
  you get `InsecurePermissions { path, mode }`.

## Acting as the user with kube-rs

Build one client per signed-in user and let RBAC decide what they may do. The controller's own
service account only needs `impersonate` on `users` and `groups`.

```rust,ignore
use kube::client::ClientBuilder;
use mbr_k8s_auth::{ImpersonationConfig, ImpersonationLayer};

let config = kube::Config::incluster()?;
let layer = ImpersonationLayer::for_identity(&ImpersonationConfig::default(), Some(&identity))?;
let client = ClientBuilder::try_from(config)?.with_layer(&layer).build();
// client now sends `Impersonate-User: https://idp.example#2f1c…` and
// `Impersonate-Group: mbr:admin` on every request.
```

The layer is plain tower; the compile-tested form is in the crate docs. `kube` is not a dependency
of this crate: spec `009-kube` brings the client wiring.

```yaml
# ClusterRole for the controller's service account
rules:
  - apiGroups: [""]
    resources: ["users", "groups"]
    verbs: ["impersonate"]
```

## Secret key volume

```yaml
volumes:
  - name: master-key
    secret:
      secretName: keel-master-key
      defaultMode: 0400
env:
  - name: MASTER_KEY_FILE
    value: /etc/keel/master-key/key
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
