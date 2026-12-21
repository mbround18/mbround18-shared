## Purpose
Postgres adapter for `mbr-feed-core`, and the one `LISTEN` connection a process needs: `PgListenerHub::start(&pool)` holds the process's single `LISTEN` connection (its own one-connection pool, `application_name` `mbr-feed-listener`) and hands out `broadcast::Receiver<Notice>` per channel, with `Notice::Gap` after every reconnect (backoff 250 ms to 30 s); `PgSource::<T>::builder(pool, table)` reads `id > cursor ORDER BY id LIMIT batch` with `clock_timestamp()` in the same statement; `notify_trigger_sql` / `install_notify_trigger` add a statement-level `AFTER INSERT` trigger that calls `pg_notify(channel, '')`. Feature `invalidations` adds `PgInvalidations`, the `mbr-cache-local` transport on the same hub.

## When not to use
- Do not start more than one `PgListenerHub` per process; clone it. Each hub holds a connection.
- Do not put row data in notification payloads; the trigger sends an empty payload and the source reads the table. Payloads are capped at 8,000 bytes and lost on reconnect.
- Do not stamp rows with `now()`; use `DEFAULT clock_timestamp()`, or a long transaction's rows look older than they are and the cursor can pass them.
- Do not use it behind PgBouncer in transaction mode for the listener; `LISTEN` needs a session.

## Features
| Feature | Default | Adds |
|---|---|---|
| `invalidations` | no | `PgInvalidations::new(pool, &hub)`: `mbr-cache-local` forgets on channel `mbr_cache_<name>` |
| `otel` | no | forwards to `mbr-feed-core/otel` |
| `integration` | no | the testcontainers tests (`make test-integration`) |

## Environment
None. It uses the `PgPool` you pass; the listener copies its connect options.

## Wiring example
```rust,ignore
install_notify_trigger(&pool, "world_events", "world_events").await?;   // once, in a migration step
let hub = PgListenerHub::start(&pool).await?;                            // one per process
health.register(hub.health());                                           // degraded while reconnecting

let source = PgSource::<WorldEvent>::builder(pool.clone(), "world_events").batch(500).build()?;
let feed = Feed::builder("world_events", source, sink).spawn()?;
feed.wake_on(hub.subscribe("world_events").await?);
```

## Test adapter
Use `mbr-feed-core`'s `MemSource` for unit tests. The integration tests (`tests/race.rs`, `wake.rs`, `source.rs`, `trigger.rs`, `invalidations.rs`) run each case in its own database on a shared testcontainers Postgres, and kill the listener with `pg_terminate_backend` to test gaps.
