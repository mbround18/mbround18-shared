//! US2 against Postgres: woken for latency, polled for correctness, one listener (035 T017).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Event, eventually, fresh_db};
use mbr_feed_core::{EventSink, Feed, Start};
use mbr_feed_postgres::{Notice, PgListenerHub, PgSource, install_notify_trigger};

#[derive(Clone, Default)]
struct Arrivals(Arc<Mutex<Vec<(i64, Instant)>>>);

impl EventSink for Arrivals {
    type Row = Event;
    fn publish(&self, row: Event) -> usize {
        self.0.lock().unwrap().push((row.id, Instant::now()));
        1
    }
}

impl Arrivals {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn woken_rows_arrive_within_100_ms() {
    let db = fresh_db("feed_wake_latency").await;
    install_notify_trigger(&db.pool, "events", "events")
        .await
        .unwrap();
    let hub = PgListenerHub::start(&db.pool).await.unwrap();
    let source = PgSource::<Event>::builder(db.pool.clone(), "events")
        .build()
        .unwrap();
    let sink = Arrivals::default();
    let feed = Feed::builder("wake", source, sink.clone())
        .poll_interval(Duration::from_secs(1))
        .start(Start::After(0))
        .spawn()
        .unwrap();
    feed.wake_on(hub.subscribe("events").await.unwrap());
    tokio::time::sleep(Duration::from_millis(200)).await;

    let mut latencies = Vec::new();
    for n in 0..100 {
        let committed = Instant::now();
        let id = db.insert(&[n]).await[0];
        assert!(
            eventually(Duration::from_secs(2), || sink.count()
                > usize::try_from(n).unwrap())
            .await
        );
        let arrived = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1;
        latencies.push(arrived.saturating_duration_since(committed));
    }
    latencies.sort_unstable();
    assert!(
        latencies[94] <= Duration::from_millis(100),
        "p95 {:?}",
        latencies[94]
    );
    feed.stop().await;
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn channels_get_only_their_own_payloads_over_one_connection() {
    let db = fresh_db("feed_wake_channels").await;
    let hub = PgListenerHub::start(&db.pool).await.unwrap();
    let mut a = hub.subscribe("chan_a").await.unwrap();
    let mut b = hub.subscribe("chan_b").await.unwrap();
    let mut a2 = hub.clone().subscribe("chan_a").await.unwrap();
    for (channel, payload) in [("chan_a", "one"), ("chan_b", "two")] {
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(channel)
            .bind(payload)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let got = |r| tokio::time::timeout(Duration::from_secs(2), r);
    assert_eq!(
        got(a.recv()).await.unwrap().unwrap(),
        Notice::Payload("one".into())
    );
    assert_eq!(
        got(a2.recv()).await.unwrap().unwrap(),
        Notice::Payload("one".into())
    );
    assert_eq!(
        got(b.recv()).await.unwrap().unwrap(),
        Notice::Payload("two".into())
    );
    assert!(a.try_recv().is_err());
    assert_eq!(
        db.listener_pids().await.len(),
        1,
        "one connection for every channel"
    );
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn a_killed_listener_sends_a_gap_and_rows_still_arrive_by_the_timer() {
    let db = fresh_db("feed_wake_killed").await;
    install_notify_trigger(&db.pool, "events", "events")
        .await
        .unwrap();
    let hub = PgListenerHub::start(&db.pool).await.unwrap();
    let mut notices = hub.subscribe("events").await.unwrap();
    let source = PgSource::<Event>::builder(db.pool.clone(), "events")
        .build()
        .unwrap();
    let sink = Arrivals::default();
    let feed = Feed::builder("killed", source, sink.clone())
        .poll_interval(Duration::from_millis(200))
        .start(Start::After(0))
        .spawn()
        .unwrap();
    feed.wake_on(hub.subscribe("events").await.unwrap());

    db.kill_listener().await;
    db.insert(&[1, 2, 3]).await;
    assert!(
        eventually(Duration::from_secs(3), || sink.count() == 3).await,
        "rows by the timer"
    );

    let gap = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if notices.recv().await.unwrap() == Notice::Gap {
                return;
            }
        }
    })
    .await;
    assert!(gap.is_ok(), "subscribers are told about the gap");
    assert!(eventually(Duration::from_secs(5), || hub.is_connected()).await);

    // Listening again covered the old channel.
    db.insert(&[4]).await;
    let woken = tokio::time::timeout(Duration::from_secs(2), notices.recv()).await;
    assert_eq!(woken.unwrap().unwrap(), Notice::Payload(String::new()));
    assert_eq!(db.listener_pids().await.len(), 1);
    feed.stop().await;
}
