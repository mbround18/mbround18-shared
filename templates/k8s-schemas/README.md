# Schemas for `make k8s-check`

One JSON Schema for each kind that `templates/k8s` renders. They are kept here so the check
gives the same answer every time and doesn't fail when a download does.

| File | Kind | Source |
|---|---|---|
| `deployment-apps-v1.json`, `secret-v1.json`, `service-v1.json` | Kubernetes 1.33.0 | [yannh/kubernetes-json-schema](https://github.com/yannh/kubernetes-json-schema) at `d1c4696e4196b30341bd6831f1eaead0585ce936`, `v1.33.0-standalone-strict/` (Apache-2.0) |
| `httproute-gateway-v1.json` | Gateway API `HTTPRoute` v1 | [datreeio/CRDs-catalog](https://github.com/datreeio/CRDs-catalog) at `b2fda0af6c83ddb67f0f3190d0170c5daac622e6`, `gateway.networking.k8s.io/httproute_v1.json` (MIT) |

The only change is that whitespace was removed, with `jq -c .`.

## Add a kind or move to a newer Kubernetes

When the template gains a kind with no file here, the check fails with `could not find schema`.
Name the file `<kind>-<first part of the API group>-<version>.json`, all lower case, and leave the
group out for core kinds:

```sh
curl -fsSL https://raw.githubusercontent.com/yannh/kubernetes-json-schema/<commit>/v1.33.0-standalone-strict/ingress-networking-v1.json \
  | jq -c . > templates/k8s-schemas/ingress-networking-v1.json
```

For a newer Kubernetes, fetch every file from that version's directory again. Then update the table.
