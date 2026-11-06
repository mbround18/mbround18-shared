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

Flags: `--port`, `--host` (default `127.0.0.1`), `--url http://...` (overrides both and the path), `--timeout` (humantime, default `2s`, bounds connect + read). A redirect counts as failure. When the port was defaulted and the connection is refused, stderr adds `(is PORT set? defaulted to 8080)`.

## Wiring example
```rust
// Dockerfile:
//   (templates/Dockerfile builds it in a `probe` stage for the image's architecture)
//   COPY --from=probe /app/mbr-probe /mbr-probe
//   HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD ["/mbr-probe", "live"]
// Kubernetes:
//   readinessProbe: {exec: {command: ["/mbr-probe", "ready"]}, periodSeconds: 10}
fn main() {}
```

## Test adapter
`tests/probe.rs` serves 200 / 503 routes with `mbr_testkit_http::spawn` and runs the binary through `assert_cmd`, checking the exit code and stderr; a closed port checks the timeout bound.
