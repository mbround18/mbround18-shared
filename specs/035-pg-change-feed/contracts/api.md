# Public API: mbr-feed (035)

## mbr-feed-core

```rust
pub struct RowStamp { pub id: i64, pub at: SystemTime }
pub trait Stamped { fn stamp(&self) -> RowStamp; }
pub struct Batch<R> { pub rows: Vec<R>, pub now: SystemTime }

pub trait EventSource: Send + Sync + 'static {
    type Row: Stamped + Send + 'static;
    fn poll(&self, after: i64) -> impl Future<Output = Result<Batch<Self::Row>, FeedError>> + Send;
    fn high_water(&self) -> impl Future<Output = Result<i64, FeedError>> + Send;
}
pub trait EventSink: Send + Sync + 'static {
    type Row;
    fn publish(&self, row: Self::Row) -> usize;   // receivers reached
    fn reap(&self) -> usize { 0 }
}

let feed: FeedHandle = Feed::builder("world_events", source, sink)
    .poll_interval(Duration::from_millis(100))
    .commit_grace(Duration::from_secs(2))
    .start(Start::AfterNewest)
    .spawn()?;                                     // Err(ConfigError) before anything runs
feed.wake();                                       // or: feed.wake_on(receiver_of_notices)
feed.metrics();                                    // Arc<FeedMetrics>
feed.stop().await;                                 // tests and shutdown; otherwise runs for the process

pub struct Relay;                                  // public for consumers with their own loop
impl Relay { pub fn new(after: i64) -> Self; pub fn absorb<R: Stamped>(&mut self, b: Batch<R>, grace: Duration) -> Vec<R>; pub fn cursor(&self) -> i64; }

let router = Arc::new(TopicRouter::<Uuid, Event>::new(256));
let sink = RouterSink::new(router.clone(), |e: &Event| e.world_id);
let rx = router.subscribe(world_id);
```

Feature `mem`: `MemSource::new()`, `.push(row)`, `.hold(id)` / `.release(id)` (stage out-of-order commits), `.fail_next(err)`, `.hang_next()`, `.panic_next()`.

Feature `testkit`: `source_conformance!(make, insert)`.

Feature `otel`: the instruments in research R10.

## mbr-feed-postgres

```rust
let hub = PgListenerHub::start(&pool).await?;      // one per process; clone freely
let notices: broadcast::Receiver<Notice> = hub.subscribe("world_events").await?;

let source = PgSource::<WorldEvent>::builder(pool.clone(), "world_events")
    .id_column("id").stamp_column("created_at").batch(500).build()?;   // validated identifiers

let feed = Feed::builder("world_events", source, sink).spawn()?;
feed.wake_on(hub.subscribe("world_events").await?);

let sql = notify_trigger_sql("world_events", "world_events")?;          // for migrations
install_notify_trigger(&pool, "world_events", "world_events").await?;  // tests and quick starts

mbr_health::HealthChecks::new().add(hub.health()).add(feed_health(&feed));
```

`WorldEvent` implements `sqlx::FromRow` and `Stamped`. `PgSource` runs:

```sql
SELECT t.*, clock_timestamp() AS mbr_feed_now FROM <table> t WHERE <id> > $1 ORDER BY <id> LIMIT $2
```

`high_water` runs `SELECT coalesce(max(<id>), 0)`.

## Errors

- `FeedError` (`#[non_exhaustive]`): `Source(String)` and `Timeout`.
- `ConfigError` (`#[non_exhaustive]`): one variant per invalid field.
- `mbr_feed_postgres::Error` (`#[non_exhaustive]`): `Identifier`, `Connect`, `Listen` and `Query`. Each message names the table or channel, never a row.

## Telemetry

| Name | Kind | Labels |
|---|---|---|
| `feed.poll` | span | `feed`, `outcome` (`ok`, `error`, `timeout`, `panic`), `rows` |
| `feed.listener` | span or event | `state` (`connected`, `lost`, `retrying`) |
| `mbr_feed.polls`, `.sent`, `.dropped`, `.errors`, `.panics`, `.timeouts`, `.wakes` | counters | `feed` |
| `mbr_feed.cursor` | gauge | `feed` |
