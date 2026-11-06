## Purpose
NATS JetStream adapter for `mbr-events-core`. `NatsConfig::from_env()` (or `NatsArgs` with `clap`) reads `NATS_*`, requires exactly one credential family (`CredentialSpec::{Creds, NKey, Token, UserPass}`) and TLS unless `NATS_DANGER_PLAINTEXT`; `ConnectionManager::connect(&cfg)` opens one hardened `async_nats` client, tracks `ConnState` and implements `mbr_health::HealthCheck` named `nats` (`Up` only when connected). `NatsBus::{connect, connect_with_clock, from_manager}` implements `Publisher` (headers `Nats-Msg-Id` = envelope id, `Content-Type`, `Mbr-*`, `PubAck` within `request_timeout`) and `Subscriber` (durable pull consumers; a durable deleted on the server is recreated); `ensure_stream(&StreamSpec::new(name, subjects).max_age/retention/storage/replicas/description/without_dead_letter)` creates or widens a stream and returns `EventsError::StreamConflict { name, field }` for anything it will not change. `Bus::from_env(clock)` → `Bus::Nats` with `NATS_URL`, `Bus::Memory` otherwise where `NATS_ALLOW_INLINE_FALLBACK` permits (debug default), with `into_dyn()` for `Arc<dyn DynBus>`. KV: `Kv` trait (`create/get/put/update(rev)/delete(rev)/entries/watch_all`) implemented by `JetStreamKv` (`nats.kv(bucket)`, `nats.ensure_kv(bucket, max_age)`) and `MemoryKv`; `Lease::acquire(kv, key, ttl, clock)` gives one holder per key with `renew`/`release`, expiry judged from the stored `expires_at` by the caller's `Clock`; `Switches::watch(&kv)` keeps a live snapshot of boolean flags (`is_enabled`, `set`). Re-exports `async_nats` and the `ConsumerLoop*` types.

## When not to use
- Do not call `async_nats::connect(url)` yourself; you lose TLS enforcement, credential loading, state tracking, the health check and the drain bound.
- Do not create streams from a consumer; one service owns each stream and calls `ensure_stream` at startup.
- Do not set `NATS_DANGER_PLAINTEXT` outside tests and local Compose; `check-config` reports it.
- Do not use `Lease` for sub-second contention or as a lock inside a request; it is a coarse leader/once-only guard with TTL semantics.
- Do not treat `Switches` as authorisation; it is a feature switch, not a policy store.

## Features
- `clap`: `NatsArgs`, a flattenable `clap::Args` group over the `NATS_*` variables (secrets hidden from `--help` and `Debug`).
- `mem`: `Bus::Memory` fallback and `MemoryKv` (re-exports `mbr-events-core/mem`).
- `otel`: W3C `traceparent`/`tracestate` propagation on publish and receive via `tracing-opentelemetry`.
- `integration`: Docker-backed tests (`make integration-events`); containers come from `mbr-events-testkit/integration`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `NATS_URL` | unset | Comma-separated server URLs (`nats://`, `tls://`, `ws://`); userinfo in the URL is a `Config` error. Unset → `Memory` only when `NATS_ALLOW_INLINE_FALLBACK`. |
| `NATS_CLIENT_NAME` | service name | `ConnectOptions::name` |
| `NATS_CONNECT_TIMEOUT`, `NATS_REQUEST_TIMEOUT`, `NATS_DRAIN_TIMEOUT` | `5s`, `10s`, `5s` | humantime durations |
| `NATS_ALLOW_INLINE_FALLBACK` | `true` debug / `false` release | `Bus::from_env` falls back to `Memory` with one warning |
| `NATS_PROBE_ROUND_TRIP` | `false` | health check also performs a 2 s `flush()` |
| `NATS_CREDS_FILE` \| `NATS_NKEY_SEED(_FILE)` \| `NATS_TOKEN(_FILE)` \| `NATS_USER`+`NATS_PASSWORD(_FILE)` | none | exactly one family; two set → `Config` at startup |
| `NATS_DANGER_PLAINTEXT` | `false` | `false` → `require_tls(true)`; `true` → one `warn!` at connect |
| `NATS_TLS_CA_FILE` | unset | extra root certificate (PEM) |
| `NATS_TLS_CLIENT_CERT_FILE`, `NATS_TLS_CLIENT_KEY_FILE` | unset | mTLS; both or neither |
| `NATS_TLS_FIRST` | `false` | `tls_first()` for `handshake_first` servers |
| `NATS_CONSUMER_{MAX_DELIVER,ACK_WAIT,BACKOFF,BATCH_SIZE,EXPIRES,CONCURRENCY,DEAD_LETTER,DRAIN_TIMEOUT}` | `5`, `30s`, `1s,5s,30s,2m,10m`, `32`, `5s`, `1`, `true`, `5s` | `ConsumerSpec::from_env()` overlay; `from_env_prefixed` scopes per consumer |

## Wiring example
```rust
let clock: Arc<dyn Clock> = Arc::new(SystemClock);
let bus = Bus::from_env(clock.clone()).await?;                // NATS_URL → NatsBus; unset in debug → Memory + warn
if let Bus::Nats(nats) = &bus {
    nats.ensure_stream(&StreamSpec::new("ORDERS", ["orders.>"]).max_age(Duration::from_secs(7 * 86_400))).await?;
    checks = checks.hard("nats", nats.connection().clone());  // ConnectionManager: HealthCheck "nats"
    let kv = nats.ensure_kv("LEASES", Duration::from_secs(120)).await?;
    if let Some(mut lease) = Lease::acquire(kv.clone(), "nightly-reindex", Duration::from_secs(60), clock.clone()).await? {
        reindex().await?; lease.renew().await?; lease.release().await?;
    }
}
let publisher: Arc<dyn DynPublisher> = boxed_publisher(bus.clone());
publisher.publish(&Envelope::new(clock.as_ref(), OrderPlaced { order_id: "o-1".into(), total_cents: 1200 })).await?;
// consumers: ConsumerLoop::builder().bus(bus.clone())…  (see mbr-events-core)
// shutdown: cancel consumers, then `nats.drain().await?`
```

## Test adapter
`Bus::Memory(Memory::new(FakeClock::epoch()))` and `MemoryKv::new()` (feature `mem`) replace the broker offline; `mbr_events_testkit::containers::nats()` (with `with_auth` and `restartable` variants) starts `nats:2-alpine` for `--features integration` tests, which set `NATS_DANGER_PLAINTEXT` because the container has no certificate.
