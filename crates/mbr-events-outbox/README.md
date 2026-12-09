# mbr-events-outbox

Transactional outbox on `mbr-store-postgres`: `Outbox::enqueue(&mut tx, &envelope)` inside your own `sqlx` transaction, a `FOR UPDATE SKIP LOCKED` relay to any `Publisher`, and an `OutboxHealth` check on the backlog.

```toml
[dependencies]
mbr-events-outbox = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.3.0" }
```

Guide: [`docs/guides/events.md`](../../docs/guides/events.md). Spec: [`specs/008-events`](../../specs/008-events/spec.md).

Copy `migrations/0001_mbr_outbox.sql` into your own migration chain (every `sqlx` migrator shares `_sqlx_migrations`); run `MIGRATOR` directly only on a database with no other chain. `RelayConfig::from_env()` reads `OUTBOX_*`.
