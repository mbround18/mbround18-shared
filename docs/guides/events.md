# Events: NATS JetStream, consumers, outbox, KV

Every mbround18 service that publishes or consumes events uses the same four crates, so one
envelope, one set of `NATS_*` variables, one TLS rule and one readiness shape fit every
deployment in `fluxified`. This guide is for people wiring a service; API detail lives in each
crate's `llms.md`.

| Need | Crate | Test double |
|---|---|---|
| Typed events, the `Publisher`/`Subscriber` ports, the `ConsumerLoop` | `mbr-events-core` | `Memory` (feature `mem`) |
| A broker: JetStream publish, durable pull consumers, streams, credentials, health, KV | `mbr-events-nats` | `Bus::Memory`, `MemoryKv` (feature `mem`) |
| Events committed in the same transaction as the data | `mbr-events-outbox` | `outbox_suite` on a Postgres container |
| Conformance suites, scripted handlers, a NATS container | `mbr-events-testkit` | |

## The envelope contract

Every message is an `Envelope<T>` encoded as JSON:

| Field | Header | Meaning |
|---|---|---|
| `id` (UUID v7) | `Nats-Msg-Id` | Dedupe key; JetStream drops a second publish with the same id inside the stream's duplicate window |
| `subject` | the NATS subject | `T::SUBJECT` unless `with_subject` overrides it; validated (no wildcards, no empty tokens) |
| `occurred_at` | | From the injected `Clock`, never `Utc::now()` |
| `correlation_id` | `Mbr-Correlation-Id` | Request id or parent event id |
| `schema_version` | `Mbr-Schema-Version` | `T::VERSION` (default 1); bump it when the payload shape changes |
| `payload: T` | body, `Content-Type: application/json` | Your type |

W3C `traceparent`/`tracestate` ride along when `mbr-events-nats` is built with `otel`. Dead
letters go to `<subject>.dead` with `Mbr-Error`, `Mbr-Error-Detail`, `Mbr-Attempts`,
`Mbr-Original-Subject` and `Mbr-Dead-Lettered-At` headers and the original body.

Define an event once, in the crate that owns the data:

```rust
#[derive(Serialize, Deserialize)]
pub struct OrderPlaced { pub order_id: String, pub total_cents: i64 }
impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }
```

## Stream ownership

One service owns each stream and calls `ensure_stream` at startup; consumers never create
streams. `ensure_stream` creates a missing stream, widens subjects and raises `max_age`,
`replicas` and limits, and returns `EventsError::StreamConflict { name, field }` for anything
it will not change (retention, storage, shrinking a limit). Fix those with the `nats` CLI.

```rust
nats.ensure_stream(
    &StreamSpec::new("ORDERS", ["orders.>"])
        .max_age(Duration::from_secs(7 * 86_400))
        .retention(Retention::Limits)
        .replicas(3),
).await?;
```

Dead-letter subjects (`orders.>.dead` expands from the spec) are part of the same stream
unless you call `without_dead_letter()`. A subject owned by stream A must never appear in
stream B; JetStream rejects overlapping subjects and `ensure_stream` surfaces that as
`StreamConflict`.

## Consumer migration

Before (gh-audit `knock-knock/src/jobs.rs`, one of ten copies across slam and gh-audit):

```rust
let consumer = stream.get_or_create_consumer("assigner", pull::Config {
    durable_name: Some("assigner".into()), filter_subject: ASSIGN_SUBJECT.into(), max_deliver: 3, ..Default::default()
}).await?;
let mut msgs = consumer.messages().await?;
while let Some(m) = msgs.next().await {
    let m = m?;
    match serde_json::from_slice::<AssignReq>(&m.payload) {
        Ok(req) => match assign_one(&gh, &pool, &req).await {
            Ok(()) => { let _ = m.ack().await; }
            Err(e) => {
                let kind = if is_permanent(&e) { AckKind::Term } else { AckKind::Nak(Some(Duration::from_secs(60))) };
                let _ = m.ack_with(kind).await;
            }
        },
        Err(_) => { let _ = m.ack_with(AckKind::Term).await; }
    }
}
```

After: the handler body is unchanged, everything else is a `ConsumerSpec`.

```rust
impl Event for AssignReq { const SUBJECT: &'static str = ASSIGN_SUBJECT; }

let spec = ConsumerSpec::builder(STREAM, "assigner")
    .filter(ASSIGN_SUBJECT)
    .max_deliver(3)
    .from_env_prefixed("NATS_CONSUMER_ASSIGNER")   // ops can tune ack_wait/backoff without a release
    .finish()?;
ConsumerLoop::builder()
    .bus(bus.clone())
    .spec(spec)
    .handler(move |env: Envelope<AssignReq>, _ctx| {
        let (gh, pool) = (gh.clone(), pool.clone());
        async move {
            match assign_one(&gh, &pool, &env.payload).await {
                Ok(()) => Ok(Outcome::Ack),
                Err(e) if is_permanent(&e) => Err(HandlerError::Permanent(e.into())),
                Err(e) => Err(HandlerError::Retry(e.into())),
            }
        }
    })
    .readiness(readiness.clone())                   // declares `consumer:assigner` in /readyz
    .finish()
    .run(shutdown.cancelled())
    .await?;
```

What you get for free: undecodable bodies are dead-lettered instead of silently termed,
retries follow the attempt-indexed `Backoff` table (`1s,5s,30s,2m,10m`) instead of a flat
60 s, exhausted deliveries land on `<subject>.dead`, a deleted durable is recreated without a
restart, shutdown drains in-flight handlers within `drain_timeout`, and every delivery runs in
an `events.consume` span with the messaging attributes.

Return `Outcome::Retry(Some(d))` to override the backoff for one delivery and `Outcome::Term`
to drop a message without an error. `HandlerContext` carries `attempt`, `stream_sequence` and
the raw `headers`.

## Choosing the bus

`Bus::from_env(clock)` reads `NATS_URL`. With it set you get `Bus::Nats`; unset, a debug build
falls back to `Bus::Memory` with one warning so `cargo run` works without a broker, and a
release build fails with exit code 2 (`NATS_ALLOW_INLINE_FALLBACK` flips either default).
Wire the health check and the readiness flags:

```rust
let bus = Bus::from_env(clock.clone()).await?;
if let Bus::Nats(nats) = &bus {
    checks = checks.hard("nats", nats.connection().clone());   // Up / Reconnecting → Down
}
let readiness = Readiness::flags(&["consumer:mailer"]);          // one flag per ConsumerLoop
```

Handlers and request code depend on `Arc<dyn DynPublisher>` (`boxed_publisher(bus)`) or on
`Bus` directly; neither knows whether a broker is behind it.

## Outbox adoption

Use the outbox when an event must not be published unless the row commits, and must be
published if it does. Steps:

1. Copy `crates/mbr-events-outbox/migrations/0001_mbr_outbox.sql` into your own
   `migrations/` chain (as `apps/example-service/migrations/0002_mbr_outbox.sql`). Do not run
   `MIGRATOR` next to your own migrator: both chains share `_sqlx_migrations` and two
   version-1 files report drift.
2. In the handler, enqueue inside the business transaction and wake the relay after commit:
   ```rust
   let mut tx = store.begin().await?;
   sqlx::query("INSERT INTO orders ...").execute(&mut *tx).await.classify()?;
   Outbox::enqueue(&mut tx, &Envelope::new(clock.as_ref(), OrderPlaced { .. })).await?;
   tx.commit().await.classify()?;
   waker.wake();
   ```
3. At startup, `spawn_relay(pool, boxed_publisher(bus), RelayConfig::from_env()?, clock, shutdown)`
   and register `OutboxHealth::new(pool, cfg.backlog_threshold)` as a soft check. Cancel the
   token at shutdown and await the task.

The relay claims `OUTBOX_BATCH_SIZE` rows with `FOR UPDATE SKIP LOCKED`, so several replicas
share one table. A publish failure schedules the row by `OUTBOX_BACKOFF`; after
`OUTBOX_MAX_ATTEMPTS` the row is marked failed and left for inspection. Publishing is
at-least-once: the relay may crash between publish and marking the row sent, so consumers
must be idempotent (see the dedupe caveat below).

## Credentials

Exactly one family, read through `mbr-config` (`_FILE` variants mount Kubernetes secrets):

| Variables | Use |
|---|---|
| `NATS_CREDS_FILE` | Operator-mode `.creds` (JWT + seed); the default in `fluxified` |
| `NATS_NKEY_SEED` / `_FILE` | NKey only |
| `NATS_TOKEN` / `_FILE` | Shared token |
| `NATS_USER` + `NATS_PASSWORD` / `_FILE` | Username and password |

Two families set is a `Config` error at startup. `Debug` of `NatsConfig` and `CredentialSpec`
prints variant names only; `--help` hides values. The full table, including consumer and
outbox tuning, is in `specs/008-events/contracts/nats-config.md`.

## TLS and `danger_plaintext`

The client requires TLS (`require_tls(true)`) and fails to connect to a server that does not
offer it. `NATS_TLS_CA_FILE` adds a private CA, `NATS_TLS_CLIENT_CERT_FILE` plus
`NATS_TLS_CLIENT_KEY_FILE` turn on mTLS, and `NATS_TLS_FIRST` matches servers configured with
`handshake_first`. `ConnectionManager::connect` installs aws-lc-rs as the process-wide rustls
provider before the handshake (as `mbr_server::serve` does), so a tree that also carries
`reqwest`'s `aws-lc-rs` does not panic on the first TLS connection.
`NATS_DANGER_PLAINTEXT=true` disables the requirement with one `warn!` at
connect; the testkit sets it because `nats:2-alpine` has no certificate. For a local TLS server mint a private CA and a leaf certificate signed by it; rustls rejects a self-signed certificate presented as the end entity (`CaUsedAsEndEntity`). Production manifests
never set it, and `check-config` reports it.

## KV leases and switches

`nats.ensure_kv("LEASES", 2 * ttl)` opens a bucket; `Lease::acquire(kv, "reindex", ttl, clock)`
returns `Some` for exactly one holder. Renew inside the work loop and stop the work when
`renew` returns `LeaseLost`; `release` hands the key over immediately. Expiry is judged by the
acquirer's clock from the stored `expires_at`, so `FakeClock` drives it in tests and the
bucket's `max_age` is only a safety net.

`Switches::watch(&kv)` snapshots every key and follows changes; `is_enabled("beta")` is a
non-blocking read. Values parse as `true/false`, `1/0`, `on/off`, `yes/no`; anything else is
off with a warning. Flip one with `Switches::set(&kv, "beta", true)` or `nats kv put`.

## Dedupe window caveat

JetStream deduplicates on `Nats-Msg-Id` only inside the stream's duplicate window (two
minutes by default). An outbox retry or a producer retry outside that window publishes the same
envelope twice, and a consumer that nacks keeps receiving the same id. Treat the envelope `id`
as the idempotency key in your handler (an `INSERT … ON CONFLICT DO NOTHING` on the id, or a
processed-events table) rather than relying on the broker.

## Testing

- Unit: `Memory::new(FakeClock::epoch())`, run the loop, publish, assert `bus.acks()`;
  `redeliver_all()` drives retries without sleeping.
- Conformance: `publisher_suite`, `subscriber_suite`, `consumer_loop_suite` and `outbox_suite`
  from `mbr-events-testkit` run against `Memory` offline and against the NATS container with
  `--features integration`.
- Integration: `make integration-events` (Docker) runs the NATS container tests, including a
  forced server restart with the relay and a consumer live.
