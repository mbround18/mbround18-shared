# mbr-feed-postgres

Postgres adapter for [`mbr-feed-core`](../mbr-feed-core/README.md), and the one `LISTEN`
connection a process needs.

```toml
[dependencies]
mbr-feed-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

- `PgListenerHub::start(&pool)`: one listener per process, on its own connection, shared by
  every feed and cache. Channels are added at run time; after a reconnect every subscriber
  gets `Notice::Gap`.
- `PgSource::<Row>::builder(pool, "table")`: reads rows after the cursor, with
  `clock_timestamp()` from the same query, so the commit grace runs on the database's clock.
- `install_notify_trigger(&pool, "table", "channel")`: a statement-level trigger that wakes
  listeners on insert.
- Feature `invalidations`: `PgInvalidations`, the transport that carries
  [`mbr-cache-local`](../mbr-cache-local/README.md) forgets between replicas.

Guide: [`docs/guides/feed.md`](../../docs/guides/feed.md).
