//! SC-001: a row whose transaction commits after a higher id is delivered, once (035 T021).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Event, eventually, fresh_db};
use mbr_feed_core::{EventSink, Feed, Start};
use mbr_feed_postgres::PgSource;

#[derive(Clone, Default)]
struct Counts(Arc<Mutex<BTreeMap<i64, u32>>>);

impl EventSink for Counts {
    type Row = Event;
    fn publish(&self, row: Event) -> usize {
        *self.0.lock().unwrap().entry(row.id).or_default() += 1;
        1
    }
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn out_of_order_commits_are_delivered_once_each() {
    let db = fresh_db("feed_race").await;
    let source = PgSource::<Event>::builder(db.pool.clone(), "events")
        .build()
        .unwrap();
    let seen = Counts::default();
    let feed = Feed::builder("race", source, seen.clone())
        .poll_interval(Duration::from_millis(20))
        .wake_gap(Duration::from_millis(1))
        .commit_grace(Duration::from_secs(2))
        .start(Start::After(0))
        .spawn()
        .unwrap();

    let rounds = 100;
    for _ in 0..rounds {
        // A takes id N and holds; B takes N+1 and commits; a poll sees N+1; then A commits.
        let mut a = db.pool.begin().await.unwrap();
        sqlx::query("INSERT INTO events (topic) VALUES (1)")
            .execute(&mut *a)
            .await
            .unwrap();
        db.insert(&[2]).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        a.commit().await.unwrap();
    }
    let expected = 2 * rounds;
    assert!(
        eventually(Duration::from_secs(10), || seen.0.lock().unwrap().len()
            == expected)
        .await,
        "{} of {expected} rows arrived",
        seen.0.lock().unwrap().len()
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    let counts = seen.0.lock().unwrap().clone();
    assert!(counts.values().all(|&n| n == 1), "a row arrived twice");
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(usize::try_from(total).unwrap(), counts.len());
    feed.stop().await;
}
