# Contract: NATS configuration

Read by `NatsConfig::from_env` / `from_lookup` (`mbr-config` `Lookup`, `_FILE` rules from feature 002) and by `NatsArgs` under feature `clap`. Variable names are stable; fluxified manifests and the Dockerfile template rely on them.

## Connection

| Variable | Flag | Default | Meaning |
|---|---|---|---|
| `NATS_URL` | `--nats-url` | unset | Comma-separated server URLs (`nats://`, `tls://`, `ws://`). Userinfo in the URL is a `Config` error (async-nats ignores it). Unset → inline Memory fallback only when `NATS_ALLOW_INLINE_FALLBACK` is true. |
| `NATS_CLIENT_NAME` | `--nats-client-name` | service name | `ConnectOptions::name` |
| `NATS_CONNECT_TIMEOUT` | | `5s` | humantime |
| `NATS_REQUEST_TIMEOUT` | | `10s` | JetStream request / `PubAck` wait |
| `NATS_DRAIN_TIMEOUT` | | `5s` | bound on `drain()` at shutdown |
| `NATS_ALLOW_INLINE_FALLBACK` | | `true` in debug builds, `false` in release | `Bus::from_env` falls back to `Memory` with one warning |
| `NATS_PROBE_ROUND_TRIP` | | `false` | `HealthCheck` also performs a 2 s `flush()` |

## Credentials (exactly one family; two set → `Config` error)

| Variable(s) | `CredentialSpec` | `ConnectOptions` |
|---|---|---|
| `NATS_CREDS_FILE` | `Creds(PathBuf)` | `credentials_file(path)` |
| `NATS_NKEY_SEED` or `NATS_NKEY_SEED_FILE` | `NKey(SecretString)` | `nkey(seed)` |
| `NATS_TOKEN` or `NATS_TOKEN_FILE` | `Token(SecretString)` | `token(t)` |
| `NATS_USER` + (`NATS_PASSWORD` or `NATS_PASSWORD_FILE`) | `UserPass(String, SecretString)` | `user_and_password(u, p)` |
| none | `None` | (anonymous) |

`_FILE` values are read, one trailing newline trimmed, and the path (never the value) appears in errors. `Debug`/`Display` of `CredentialSpec` and `NatsConfig` print only the variant name. `--help` shows `[env: NATS_PASSWORD]` with no value (`hide_env_values`).

## TLS

| Variable | Default | Meaning |
|---|---|---|
| `NATS_DANGER_PLAINTEXT` | `false` | When `false`, `require_tls(true)`: the connection fails unless the server offers TLS. When `true`, a `warn!` is emitted once at connect. |
| `NATS_TLS_CA_FILE` | unset | Extra root certificate (PEM). |
| `NATS_TLS_CLIENT_CERT_FILE`, `NATS_TLS_CLIENT_KEY_FILE` | unset | mTLS client certificate; both or neither. |
| `NATS_TLS_FIRST` | `false` | `tls_first()` for servers configured with `handshake_first`. |

The testkit's `containers::nats()` returns a `NatsConfig` with `danger_plaintext = true` because `nats:2-alpine` has no certificate; production manifests never set it.

## Consumer overlay (`ConsumerSpec::from_env`, prefix `NATS_CONSUMER`)

| Variable | Default | Field |
|---|---|---|
| `NATS_CONSUMER_MAX_DELIVER` | `5` | `max_deliver` |
| `NATS_CONSUMER_ACK_WAIT` | `30s` | `ack_wait` |
| `NATS_CONSUMER_BACKOFF` | `1s,5s,30s,2m,10m` | `backoff` |
| `NATS_CONSUMER_BATCH_SIZE` | `32` | `batch_size` |
| `NATS_CONSUMER_EXPIRES` | `5s` | `expires` |
| `NATS_CONSUMER_CONCURRENCY` | `1` | `concurrency` |
| `NATS_CONSUMER_DEAD_LETTER` | `true` | `dead_letter` |
| `NATS_CONSUMER_DRAIN_TIMEOUT` | `5s` | `drain_timeout` |

A per-consumer prefix is available: `ConsumerSpec::from_env_prefixed("NATS_CONSUMER_MAILER")`.

## Outbox relay (`RelayConfig::from_env`, prefix `OUTBOX`)

| Variable | Default |
|---|---|
| `OUTBOX_BATCH_SIZE` | `100` |
| `OUTBOX_POLL_INTERVAL` | `1s` |
| `OUTBOX_BACKOFF` | `1s,5s,30s,2m,10m` |
| `OUTBOX_MAX_ATTEMPTS` | `10` |
| `OUTBOX_BACKLOG_THRESHOLD` | `1000` |
| `OUTBOX_PUBLISH_TIMEOUT` | `5s` |

## Exit behaviour

Configuration errors surface as `EventsError::Config` and, through `mbr-config`'s startup convention (002), exit code 2 before any listener binds.
