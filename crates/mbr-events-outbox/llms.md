## Purpose
Transactional outbox on `mbr-store-postgres`. `Outbox::enqueue(&mut tx, &envelope)` writes the encoded envelope into `mbr_outbox` inside the caller's `sqlx` transaction so the event commits with the data or not at all. `spawn_relay(pool, publisher: Arc<dyn DynPublisher>, RelayConfig, clock, CancellationToken) -> (JoinHandle<()>, RelayWaker)` claims rows with `FOR UPDATE SKIP LOCKED` (`batch_size`), publishes each within `publish_timeout`, marks it sent, and on failure reschedules it by the attempt-indexed `Backoff`, marking `failed` after `max_attempts`; `RelayWaker::wake()` after `tx.commit()` skips the poll interval. `relay_once(pool, publisher, cfg, clock) -> RelayReport` is the single pass for tests and cron-style callers. `OutboxHealth::new(pool, backlog_threshold)` is a soft `HealthCheck` named `outbox` (`Degraded` above the threshold or when the table is missing: `MISSING_TABLE`). `MIGRATOR` embeds `migrations/0001_mbr_outbox.sql`; `OutboxRow`/`OutboxState` expose the row shape. Delivery is at-least-once: consumers must treat the envelope `id` as their idempotency key.

## When not to use
- Do not use when losing an event on crash is acceptable; publish straight to the bus.
- Do not run `MIGRATOR` next to your own migrator; copy the SQL into your chain (both share `_sqlx_migrations`).
- Do not share one `mbr_outbox` table across services; each service owns its outbox and relay.
- Do not call `Outbox::enqueue` outside the business transaction; that is exactly the race the outbox exists to remove.

## Features
- `integration`: Docker-backed Postgres tests (`make integration-events`); containers come from `mbr-store-testkit/integration`.

## Environment
`RelayConfig::from_env()` through `mbr_config::Lookup`:

| Variable | Default | Meaning |
|---|---|---|
| `OUTBOX_BATCH_SIZE` | `100` | rows claimed per pass |
| `OUTBOX_POLL_INTERVAL` | `1s` | idle sleep between passes (`wake()` cuts it short) |
| `OUTBOX_BACKOFF` | `1s,5s,30s,2m,10m` | reschedule table by attempt |
| `OUTBOX_MAX_ATTEMPTS` | `10` | then the row is marked `failed` |
| `OUTBOX_BACKLOG_THRESHOLD` | `1000` | pending rows above which `OutboxHealth` reports `Degraded` |
| `OUTBOX_PUBLISH_TIMEOUT` | `5s` | bound on each publish |

## Wiring example
```rust
// migrations/0002_mbr_outbox.sql is a copy of crates/mbr-events-outbox/migrations/0001_mbr_outbox.sql
let cfg = RelayConfig::from_env()?;
let (relay, waker) = spawn_relay(db.pool().clone(), boxed_publisher(bus.clone()), cfg.clone(), clock.clone(), shutdown.child_token());
checks = checks.soft("outbox", OutboxHealth::new(db.pool().clone(), cfg.backlog_threshold));

// in the handler
let mut tx = db.begin().await?;
sqlx::query("INSERT INTO orders (id, total_cents) VALUES ($1, $2)").bind(&id).bind(total).execute(&mut *tx).await.classify()?;
Outbox::enqueue(&mut tx, &Envelope::new(clock.as_ref(), OrderPlaced { order_id: id.clone(), total_cents: total })).await?;
tx.commit().await.classify()?;
waker.wake();

// shutdown: cancel the token, then `relay.await`
```

## Test adapter
`mbr_events_testkit::outbox_suite(&driver, &Memory::new(clock.clone()), &clock)` (an `OutboxDriver` over your pool) runs the conformance cases against a `mbr_store_testkit::containers::postgres()` database; `relay_once` with a `Memory` bus and `set_failing(true)` exercises the backoff path deterministically.
