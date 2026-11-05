# Configuring a service

Every mbround18 service built on `mbr-config` reads its settings the same way. This guide is for
operators and deployers; crate wiring is in [`crates/mbr-config/llms.md`](../../crates/mbr-config/llms.md).

## Precedence

Later layers override earlier ones, key by key:

```
defaults (compiled in)
  < TOML file          --config / <PREFIX>_CONFIG, or the path the service hard-codes
    < environment      <PREFIX>_SECTION__KEY, plus the standard names below
      < CLI flags      only flags you actually pass
→ validate             exit 2 on any error
```

Run `<service> check-config` to print the result of that merge with every secret shown as
`"[REDACTED]"`. It exits 0 when the configuration is valid and 2 when it is not, so it works as a
Kubernetes init container or a CI step:

```yaml
initContainers:
  - name: check-config
    image: ghcr.io/mbround18/my-service:1.2.3
    args: ["check-config"]
    envFrom: [{ secretRef: { name: my-service } }]
```

## Standard variables

These names are shared across services and with the Dockerfile template and fluxified manifests.

| Variable | Flag | Default | Meaning |
|---|---|---|---|
| `HOST` | `--host` | `0.0.0.0` | Bind address |
| `PORT` | `--port` | `8080` | Listen port |
| `STATIC_DIR` | `--static-dir` | `./dist` | Built frontend; `index.html` must exist |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | `--otel-endpoint` | unset (exporting off) | OTLP collector |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `--otel-protocol` | `grpc` | `grpc` or `http/protobuf` |
| `OTEL_SERVICE_NAME` | `--service-name` | crate name | Service name in telemetry |
| `LOG_FORMAT` | `--log-format` | `text` | `text` or `json` |
| `DATABASE_URL` | `--database-url` | required when a database is used | PostgreSQL DSN (secret) |
| `DATABASE_URL_FILE` | `--database-url-file` | | File holding the DSN |
| `DATABASE_URL_BASE64` | | | Base64 DSN (for tooling that cannot mount files) |
| `OWNER_DATABASE_URL` (`_FILE`, `_BASE64`) | `--owner-database-url`, `--owner-database-url-file` | unset | DSN with DDL rights, for migrations |
| `DATABASE_APP_ROLE` | `--database-app-role` | unset | `SET ROLE` after connecting |
| `DATABASE_MAX_CONNECTIONS` | `--database-max-connections` | `10` | Pool upper bound |
| `DATABASE_MIN_CONNECTIONS` | `--database-min-connections` | `0` | Idle connections kept open |
| `DATABASE_ACQUIRE_TIMEOUT` | `--database-acquire-timeout` | `5s` | Wait for a pooled connection |
| `DATABASE_IDLE_TIMEOUT` | `--database-idle-timeout` | unset | Close idle connections after |
| `DATABASE_STATEMENT_TIMEOUT` | `--database-statement-timeout` | unset | Server-side statement timeout |
| `TLS_CERT` | `--tls-cert` | unset | PEM chain; with `TLS_KEY` enables TLS |
| `TLS_KEY` | `--tls-key` | unset | PEM private key |
| `TLS_REDIRECT_PORT` | `--tls-redirect-port` | unset | Plain-HTTP port redirecting to HTTPS |
| `PROXY_PROTOCOL_TRUSTED` | `--proxy-protocol-trusted` | empty | Comma-separated CIDRs allowed to send PROXY headers |

Durations accept `500ms`, `5s`, `2m`, `1h` or a bare number of seconds.

## Secrets: `NAME`, `NAME_FILE`, `NAME_BASE64`

Any secret can be given three ways, consulted in this order:

1. `NAME` with the value itself (fine for local development).
2. `NAME_FILE` with a path, typically a mounted Kubernetes Secret such as `/run/secrets/dsn`.
   One trailing newline is trimmed, so `echo` and `kubectl create secret --from-file` both work.
3. `NAME_BASE64` with the standard-alphabet base64 encoding of the value.

An empty `NAME` is treated as unset. If more than one is set, the first wins and the service logs
a warning naming the ignored variants. The value never appears in logs, errors or `check-config`.

## Service-specific settings

Settings that are not in the table above are set with the service's prefix. For a service whose
prefix is `APP`:

| Form | Example | Sets |
|---|---|---|
| TOML file | `APP_CONFIG=/etc/app/config.toml` | the whole file |
| Nested env key | `APP_LISTEN__PORT=9000` | `[listen] port` |
| Top-level env key | `APP_DRAIN_TIMEOUT_SECS=30` | `drain_timeout_secs` |

Rules:

- Two underscores (`__`) separate nesting levels; a single underscore is part of the key name.
- Keys are case-insensitive in the environment and lowercase in TOML.
- Values are parsed as TOML scalars: `9000` is a number, `true` a boolean, `"x"` or `x` a string.
- Arrays cannot be set element by element from the environment; put them in the TOML file.
- Unknown keys are rejected. A typo in a key is a startup failure, not a silent default.
- If `APP_CONFIG` is set, the file must exist. A typo in the path is also a startup failure.

## Exit codes

| Code | Meaning | What to check |
|---|---|---|
| 0 | started, or `check-config` passed | |
| 1 | runtime failure before serving | the `error:` line on stderr |
| 2 | configuration invalid | run `check-config`; the message names the field |
| 3 | a dependency was unreachable at startup | database, OIDC issuer, NATS |

Errors are printed as one line, `error: <message>`, on stderr. Secret values are never included.
