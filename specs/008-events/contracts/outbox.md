# Contract: Transactional outbox

`mbr-events-outbox` on `mbr-store-postgres` (007). Postgres only.

## Schema (`migrations/0001_mbr_outbox.sql`)

```sql
CREATE TABLE IF NOT EXISTS mbr_outbox (
    id              uuid        PRIMARY KEY,                 -- envelope id = Nats-Msg-Id
    subject         text        NOT NULL,
    headers         jsonb       NOT NULL DEFAULT '{}'::jsonb, -- {"Header-Name": ["v", ...]}
    payload         bytea       NOT NULL,                    -- encoded envelope body
    created_at      timestamptz NOT NULL,
    next_attempt_at timestamptz NOT NULL,
    attempts        integer     NOT NULL DEFAULT 0,
    sent_at         timestamptz,
    failed_at       timestamptz,
    last_error      text,
    CONSTRAINT mbr_outbox_terminal CHECK (sent_at IS NULL OR failed_at IS NULL)
);
CREATE INDEX IF NOT EXISTS mbr_outbox_pending_idx
    ON mbr_outbox (next_attempt_at, created_at)
    WHERE sent_at IS NULL AND failed_at IS NULL;
CREATE INDEX IF NOT EXISTS mbr_outbox_sent_at_idx ON mbr_outbox (sent_at) WHERE sent_at IS NOT NULL;
```

Embedded via `static MIGRATOR: Migrator = mbr_store_postgres::migrate!()`; adopters run `MIGRATOR.run(..)` from their own migrate step or copy the file into their migrations directory (the SQL is idempotent). A missing table makes `enqueue` fail with `StoreError::Other("mbr_outbox missing; apply mbr-events-outbox migration 0001")`.

## Enqueue

```rust
let mut tx = store.pool().begin().await?;
sqlx::query!("INSERT INTO orders ...").execute(&mut *tx).await?;
Outbox::enqueue(&mut tx, &Envelope::new(&clock, OrderPlaced { .. })).await?;
tx.commit().await?;           // rollback => nothing is ever published
waker.wake();                 // optional: immediate relay pass
```

- Writes `id`, `subject`, `headers` (envelope headers per `contracts/envelope.md`, including the current `traceparent`), `payload`, `created_at = next_attempt_at = clock.now()`.
- Never logs the payload. `Debug` on `OutboxRow` elides `payload`.

## Relay (`relay_once`)

One transaction per batch:

```sql
SELECT id, subject, headers, payload, attempts
FROM mbr_outbox
WHERE sent_at IS NULL AND failed_at IS NULL AND next_attempt_at <= $1
ORDER BY created_at
LIMIT $2
FOR UPDATE SKIP LOCKED;
```

For each row: `publisher.publish_raw(raw, headers)` bounded by `publish_timeout`.
- Success → `UPDATE mbr_outbox SET sent_at = $now WHERE id = $id`.
- Failure and `attempts + 1 < max_attempts` → `SET attempts = attempts + 1, next_attempt_at = $now + backoff.delay(attempts + 1), last_error = left($err, 1024)`.
- Failure and `attempts + 1 >= max_attempts` → `SET attempts = attempts + 1, failed_at = $now, last_error = ...` and `tracing::error!(outbox.id, subject, attempts)`.
- Commit. `remaining` = `SELECT count(*) ... WHERE pending` after commit.

`RelayReport { sent, failed, remaining }` is returned; `tracing` fields `events_outbox_sent_total`, `events_outbox_failed_total`, `events_outbox_backlog` are emitted on the `outbox.relay` span.

## Relay task (`spawn_relay`)

`loop { select! { _ = interval.tick() => {}, _ = waker.notified() => {}, _ = shutdown.cancelled() => break } ; relay_once(..) }`. A `relay_once` error (DB unavailable) is logged at `warn!` and retried on the next tick; the task never exits on transient errors. On shutdown it finishes the in-progress pass and returns `Ok(())`. Multiple replicas may run the task concurrently; `SKIP LOCKED` partitions the work.

## Guarantees

- **Atomic with the business write**: a rolled-back transaction leaves no row.
- **At-least-once**: a crash between `publish_raw` success and commit republishes with the same `Nats-Msg-Id`; JetStream drops it within `duplicate_window` (120 s default). Consumers MUST be idempotent on `envelope.id` beyond that window.
- **No concurrent double-publish**: two relays cannot hold the same row at the same time.
- **Ordering**: best-effort by `created_at` within one relay; not guaranteed across relays or after retries. Use `stream_sequence` for ordering on the consumer side.
- **Retention**: rows are kept after `sent_at`; a periodic `DELETE ... WHERE sent_at < now() - interval` is the adopter's job (`Outbox::purge_sent_before(conn, cutoff)` helper is provided).

## Health

`OutboxHealth::new(store, backlog_threshold)` implements `HealthCheck` named `outbox`: `Up` when pending count ≤ threshold, `Degraded("outbox: backlog N")` above, `Down("outbox: <StoreError>")` on query failure. Register soft.
