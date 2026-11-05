# Contract: `mbr-probe`

Static healthcheck binary for distroless images. No shell, no TLS, no async runtime.

## CLI

```text
mbr-probe <COMMAND> [OPTIONS]

Commands:
  live    GET /healthz
  ready   GET /readyz

Options:
  --url <URL>          Full URL; overrides --host/--port and the command path
  --host <HOST>        Default 127.0.0.1
  --port <PORT>        Default $PORT, else 8080          [env: PORT]
  --timeout <DUR>      Connect + read deadline, default 2s (humantime: 500ms, 2s, 1m)
  -h, --help
  -V, --version
```

## Exit codes

| Code | When | stderr |
|---|---|---|
| 0 | HTTP status 200–299 | nothing |
| 1 | status outside 2xx | `mbr-probe: GET http://127.0.0.1:8080/readyz -> 503 Service Unavailable` |
| 1 | connect refused / reset / DNS | `mbr-probe: GET <url>: connection refused (is PORT set? defaulted to 8080)` — the parenthetical appears only when neither `--url`, `--port` nor `PORT` was given |
| 1 | timeout | `mbr-probe: GET <url>: timed out after 2s` |
| 2 | bad arguments | clap usage |

stdout is never written.

## Behaviour

- HTTP/1.1 over `std::net::TcpStream` with `set_read_timeout`/`set_write_timeout` = `--timeout` and `connect_timeout`; `Connection: close`; reads only the status line.
- Follows no redirects (a 3xx is a failure: probes must hit the final path).
- `--url` accepts `http://` only; `https://` exits 2 with `tls is not supported; probe the plain http PORT`.
- Build: `cargo build -p mbr-probe --profile probe --target x86_64-unknown-linux-musl` (and `aarch64`), `[profile.probe] inherits = "release", opt-level = "z", lto = true, codegen-units = 1, panic = "abort", strip = true`. Size gate in CI: `test $(stat -c %s mbr-probe) -lt 2097152`.

## Usage sites

Dockerfile (`templates/Dockerfile`, new stage):

```dockerfile
FROM --platform=$BUILDPLATFORM rust:1.99.1-slim AS probe
RUN rustup target add x86_64-unknown-linux-musl && cargo build -p mbr-probe --profile probe --target x86_64-unknown-linux-musl
# runtime stage
COPY --from=probe /app/target/x86_64-unknown-linux-musl/probe/mbr-probe /mbr-probe
HEALTHCHECK --interval=30s --timeout=3s CMD ["/mbr-probe", "live"]
```

Kubernetes `exec` probe (alternative to `httpGet`, e.g. when the port is not exposed):

```yaml
readinessProbe: {exec: {command: ["/mbr-probe", "ready"]}, periodSeconds: 10}
```

## Tests (`apps/mbr-probe/tests/probe.rs`)

Spawn an axum router with `mbr_testkit_http::spawn`; run the binary via `assert_cmd` against `handle.addr()`: 200 → exit 0 and empty stderr; 503 → exit 1 and stderr contains `503`; closed port → exit 1 within `--timeout 500ms` (+200 ms slack measured with `Instant`); `--url https://` → exit 2.
