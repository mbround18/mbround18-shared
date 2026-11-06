## Purpose
`mbr-probe live|ready` is a static HTTP/1.1 healthcheck for distroless images that have no shell or curl. It requests `/healthz` or `/readyz` on `127.0.0.1:$PORT` (default 8080) and exits 0 on 2xx, 1 on any other status, refused connection or timeout, and 2 on bad arguments. Use it in a Dockerfile `HEALTHCHECK` or a Kubernetes `exec` probe.

## When not to use
- Do not use when the pod can use an `httpGet` probe; the kubelet's own probe is cheaper than an exec.
- Do not point it at HTTPS; it speaks plain HTTP only and exits 2 for `https://` URLs.
- Do not use it to check dependencies; it only reports what the service's health routes say.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `8080` | Port probed when `--port` and `--url` are absent |

## Wiring example
```rust
// Dockerfile:
//   COPY --from=probe /app/target/x86_64-unknown-linux-musl/probe/mbr-probe /mbr-probe
//   HEALTHCHECK --interval=30s --timeout=3s CMD ["/mbr-probe", "live"]
// Kubernetes:
//   readinessProbe: {exec: {command: ["/mbr-probe", "ready"]}, periodSeconds: 10}
fn main() {}
```

## Test adapter
`tests/probe.rs` serves 200 / 503 routes with `mbr_testkit_http::spawn` and runs the binary through `assert_cmd`, checking the exit code and stderr; a closed port checks the timeout bound.
