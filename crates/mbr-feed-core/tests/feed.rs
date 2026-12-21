//! The delivery loop on a paused clock: start-up (US1), wakes (US2), stalls (US3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbr_feed_core::{EventSink, Feed, FeedHandle, MemRow, MemSource, Start};
use mbr_health::HealthCheck as _;
use tokio::sync::broadcast;
use tokio::time::sleep;

#[derive(Clone, Default)]
struct Collect(Arc<Mutex<Vec<i64>>>);

impl Collect {
    fn ids(&self) -> Vec<i64> {
        self.0.lock().unwrap().clone()
    }
}

impl EventSink for Collect {
    type Row = MemRow;
    fn publish(&self, row: MemRow) -> usize {
        self.0.lock().unwrap().push(row.id);
        1
    }
}

fn row(source: &MemSource<MemRow>, id: i64) -> MemRow {
    MemRow {
        id,
        at: source.now(),
        topic: 0,
    }
}

fn spawn(source: &MemSource<MemRow>, sink: &Collect, start: Start, interval_ms: u64) -> FeedHandle {
    Feed::builder("test", source.clone(), sink.clone())
        .start(start)
        .poll_interval(Duration::from_millis(interval_ms))
        .poll_timeout(Duration::from_secs(1))
        .wake_gap(Duration::from_millis(10))
        .spawn()
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn start_waits_for_the_source_then_begins_after_the_newest_row() {
    let source = MemSource::new();
    source.push(row(&source, 1));
    source.push(row(&source, 2));
    source.fail_high_water(3);
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::AfterNewest, 100);
    let metrics = feed.metrics();

    sleep(Duration::from_millis(100)).await;
    assert!(!metrics.started());
    assert_eq!(metrics.errors(), 1);
    assert_eq!(source.polls(), 0, "no read before the start is known");
    assert!(!feed.health().check().await.is_up());

    sleep(Duration::from_secs(2)).await;
    assert!(metrics.started());
    assert_eq!(metrics.cursor(), 2);
    source.push(row(&source, 3));
    sleep(Duration::from_millis(200)).await;
    assert_eq!(sink.ids(), [3]);
    assert!(feed.health().check().await.is_up());
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn after_zero_delivers_everything_in_id_order_past_full_batches_of_young_rows() {
    let source = MemSource::new().with_batch(2);
    for id in [3, 1, 5, 2, 4] {
        source.push(row(&source, id));
    }
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(sink.ids(), [1, 2, 3, 4, 5]);
    assert_eq!(feed.metrics().sent(), 5);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_out_of_order_commit_arrives_once() {
    let source = MemSource::new();
    source.push(row(&source, 1));
    source.push_held(row(&source, 2));
    source.push(row(&source, 3));
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(sink.ids(), [1, 3]);
    source.release(2);
    sleep(Duration::from_millis(300)).await;
    source.advance(Duration::from_secs(5));
    sleep(Duration::from_millis(300)).await;
    assert_eq!(sink.ids(), [1, 3, 2]);
    assert_eq!(feed.metrics().cursor(), 3);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_wake_shortens_the_wait() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 1_000);
    sleep(Duration::from_millis(50)).await;
    let before = source.polls();

    source.push(row(&source, 1));
    feed.wake();
    sleep(Duration::from_millis(20)).await;
    assert_eq!(sink.ids(), [1]);
    assert_eq!(source.polls(), before + 1);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_wake_storm_coalesces() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 1_000);
    sleep(Duration::from_millis(50)).await;
    let before = source.polls();
    for _ in 0..1_000 {
        feed.wake();
    }
    sleep(Duration::from_millis(15)).await;
    let polls = source.polls() - before;
    assert!((1..=2).contains(&polls), "{polls} polls for 1,000 wakes");
    assert_eq!(feed.metrics().wakes(), 1_000);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn without_wakes_it_polls_every_interval() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    sleep(Duration::from_millis(1_050)).await;
    let polls = source.polls();
    assert!((10..=12).contains(&polls), "{polls}");
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn wake_on_turns_notices_into_wakes() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 1_000);
    let (tx, rx) = broadcast::channel::<&'static str>(4);
    feed.wake_on(rx);
    sleep(Duration::from_millis(50)).await;

    source.push(row(&source, 1));
    tx.send("insert").unwrap();
    sleep(Duration::from_millis(20)).await;
    assert_eq!(sink.ids(), [1]);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_hung_read_times_out_and_the_feed_carries_on() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    sleep(Duration::from_millis(50)).await;
    source.hang_next();
    source.push(row(&source, 1));
    let polls = feed.metrics().polls();

    sleep(Duration::from_millis(900)).await;
    assert_eq!(
        feed.metrics().polls(),
        polls,
        "a hung read keeps polls flat"
    );
    sleep(Duration::from_millis(400)).await;
    assert_eq!(feed.metrics().timeouts(), 1);
    assert_eq!(sink.ids(), [1]);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn errors_and_panics_are_counted_and_survived() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    sleep(Duration::from_millis(50)).await;
    source.fail_next("connection refused");
    source.panic_next();
    source.push(row(&source, 1));
    sleep(Duration::from_millis(500)).await;
    let m = feed.metrics();
    assert_eq!((m.errors(), m.panics()), (1, 1));
    assert_eq!(sink.ids(), [1]);
    feed.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_idle_table_is_not_a_stalled_feed() {
    let source = MemSource::new();
    let sink = Collect::default();
    let feed = spawn(&source, &sink, Start::After(0), 100);
    let health = feed.health();
    sleep(Duration::from_secs(10)).await;
    let m = feed.metrics();
    assert!(m.polls() > 50);
    assert_eq!(m.sent(), 0);
    assert!(health.check().await.is_up());

    // A loop that stops polling is reported once three timeouts pass.
    feed.stop().await;
    sleep(Duration::from_secs(4)).await;
    assert_eq!(health.check().await.reason(), Some("feed is stalled"));
}

#[test]
fn bad_settings_fail_before_anything_runs() {
    let source = MemSource::<MemRow>::new();
    let err = Feed::builder("Bad Name", source, Collect::default())
        .spawn()
        .unwrap_err();
    assert_eq!(err, mbr_feed_core::ConfigError::Name);
}
