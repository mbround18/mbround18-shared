## Purpose
Deliver each new row of an append-only table once per process, in id order where possible and never skipping a row whose transaction committed late: `Feed::builder(name, source, sink)` polls an `EventSource` (rows after a cursor, with the source's own "now"), hands rows to an `EventSink`, and advances the cursor only through rows older than `commit_grace` (2 s), so rows that commit out of id order are still delivered, once each. Wakes (`FeedHandle::wake`, `wake_on(broadcast::Receiver)`) shorten the wait; the poll (`poll_interval`, 100 ms) is what guarantees delivery. Each read runs in a spawned task under `poll_timeout` (15 s); failures, timeouts and panics are counted in `FeedMetrics` and logged once per transition. `TopicRouter<K, T>` and `RouterSink` fan rows out by key over tokio broadcast channels.

## When not to use
- Do not use it as a durable queue: delivery is once per process while it runs. A restart starts after the newest row (`Start::AfterNewest`) unless you pass `Start::After(cursor)` you stored yourself.
- Do not use it for tables whose ids are reused or rows that are updated in place; it follows inserts by a monotonically assigned id.
- Do not set the commit grace below your longest insert transaction; a row committed later than the grace after its stamp can be passed by the cursor. Stamp rows with `clock_timestamp()`, not `now()`.
- Do not use it for cross-service messaging; use `mbr-events-nats` (JetStream).

## Features
| Feature | Default | Adds |
|---|---|---|
| `mem` | no | `MemSource` (push, hold, roll back, fail, hang or panic the next read) and `MemRow` |
| `testkit` | no | `testkit::source_conformance(&source, insert, batch)`, the checks every source adapter runs; implies `mem` |
| `otel` | no | observable counters `mbr_feed.polls`, `.sent`, `.dropped`, `.errors`, `.panics`, `.timeouts`, `.wakes` and gauge `mbr_feed.cursor`, labelled `feed=<name>` |

## Environment
None. Intervals, timeouts and the grace are builder settings; `spawn` rejects inconsistent ones with `ConfigError`.

## Wiring example
```rust,ignore
let source = PgSource::<WorldEvent>::builder(pool.clone(), "world_events").build()?;
let router = Arc::new(TopicRouter::<i64, WorldEvent>::new(256));
let sink = RouterSink::new(Arc::clone(&router), |e: &WorldEvent| e.world_id);

let feed = Feed::builder("world_events", source, sink)
    .commit_grace(Duration::from_secs(2))
    .spawn()?;
feed.wake_on(hub.subscribe("world_events").await?);   // mbr-feed-postgres
health.register(feed.health());                        // down while stalled or waiting for the source

let mut world_7 = router.subscribe(7);                 // one receiver per socket
```

## Test adapter
`MemSource` (feature `mem`) scripts every case without a database: `push`, `push_held` and `release` for late commits, `roll_back`, `advance` for the clock, and `fail_next`, `hang_next` and `panic_next` for a misbehaving source. `testkit::source_conformance` checks an adapter against the contract (`tests/conformance.rs` for `MemSource`; `mbr-feed-postgres` runs it on Postgres).
