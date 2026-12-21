# Following a table: `mbr-feed-core` and `mbr-feed-postgres`

Use these crates when a service writes rows to an append-only table (world events, chat
messages, audit entries) and every process serving websockets must push each new row to its
connected clients, once, soon after it commits.

## How delivery works

The feed reads rows with an id above its cursor, on a regular poll (every 100 ms by default).
A database notification wakes it early, but the poll is what guarantees delivery: a lost
notification costs latency, never a row.

Ids are assigned when a row is inserted, not when its transaction commits. So row 11 can become
visible before row 10. A cursor that jumped to 11 would never see 10. The feed therefore:

1. sends every row the moment it sees it, and remembers which ids above the cursor it has sent;
2. moves the cursor only through rows older than the **commit grace** (2 s by default),
   stopping at the first younger row.

A row is skipped only if its transaction commits more than the grace after its timestamp.
Keep insert transactions short, and set `commit_grace` above the longest one.

### Stamp rows with the database's clock

The age of a row is measured from its timestamp column to the database's `clock_timestamp()`,
read in the same query. Two consequences:

- the column must default to `clock_timestamp()`, **not** `now()`. `now()` is the transaction's
  start time, so a slow transaction's rows look older than they are;
- application clocks don't matter; no skew between hosts eats into the grace.

```sql
CREATE TABLE world_events (
    id          bigserial   PRIMARY KEY,
    world_id    bigint      NOT NULL,
    body        jsonb       NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT clock_timestamp()
);
```

## Wiring

```rust,ignore
use mbr_feed_core::{Feed, RouterSink, RowStamp, Stamped, TopicRouter};
use mbr_feed_postgres::{PgListenerHub, PgSource, install_notify_trigger};

impl Stamped for WorldEvent {
    fn stamp(&self) -> RowStamp { RowStamp { id: self.id, at: self.created_at.into() } }
}

install_notify_trigger(&pool, "world_events", "world_events").await?;  // idempotent
let hub = PgListenerHub::start(&pool).await?;                           // one per process

let router = Arc::new(TopicRouter::<i64, WorldEvent>::new(256));
let sink = RouterSink::new(Arc::clone(&router), |e: &WorldEvent| e.world_id);
let source = PgSource::<WorldEvent>::builder(pool.clone(), "world_events").build()?;

let feed = Feed::builder("world_events", source, sink).spawn()?;
feed.wake_on(hub.subscribe("world_events").await?);

health.register(feed.health());
health.register(hub.health());
```

Each websocket subscribes to the topic it serves: `router.subscribe(world_id)`. A receiver that
falls more than the channel capacity behind gets `RecvError::Lagged`; reload that client's
state rather than trying to catch up.

## One listener per process

`PgListenerHub` holds one connection for every `LISTEN` the process does, on its own
one-connection pool, so it never takes a connection the application needs. Clone it and pass
it around. Channels are added while it runs. When the connection drops, it reconnects with
backoff, listens again, and sends every subscriber `Notice::Gap`. A feed treats a gap as a wake;
[`mbr-cache-local`](cache-local.md) clears its cache.

In `pg_stat_activity` the listener shows as `application_name = 'mbr-feed-listener'`.

## Where the feed starts

`Start::AfterNewest` (the default) starts after the newest row when the feed spawns: a process
that restarts doesn't replay history. Clients that reconnect should load current state first,
then follow the feed. To resume from a stored position, pass `Start::After(id)`.

## When the source misbehaves

Every read runs in its own task under `poll_timeout` (15 s). A read that fails, hangs or panics
is counted (`errors`, `timeouts`, `panics` in `FeedMetrics`, or `mbr_feed.*` with feature
`otel`) and logged once when the feed starts failing, and the next poll tries again.
`feed.health()` reports down while the feed waits for its source on start-up, or when no poll
has finished for three poll periods.

## Testing

`MemSource` (feature `mem`) replaces Postgres in unit tests. It can hold a row back and release
it later (a late commit), roll a row back, move the clock, and fail, hang or panic the next
read. To test your own source adapter, run `mbr_feed_core::testkit::source_conformance` against
it. The Postgres tests run with `make test-integration`.
