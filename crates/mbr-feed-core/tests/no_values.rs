//! FR-014: no row contents in logs or spans, on a delivered row or a failed read (035 T031).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbr_auth_testkit::capture_spans;
use mbr_feed_core::{EventSink, Feed, MemRow, MemSource, Start};

const MARKER: u64 = 987_654_321_123;

#[derive(Clone, Default)]
struct Keep(Arc<Mutex<Vec<MemRow>>>);

impl EventSink for Keep {
    type Row = MemRow;
    fn publish(&self, row: MemRow) -> usize {
        self.0.lock().unwrap().push(row);
        1
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn rows_never_reach_telemetry() {
    let spans = capture_spans();
    let source = MemSource::new();
    let sink = Keep::default();
    let feed = Feed::builder("no_values", source.clone(), sink.clone())
        .start(Start::After(0))
        .spawn()
        .unwrap();
    source.push(MemRow {
        id: 1,
        at: source.now(),
        topic: MARKER,
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    source.fail_next("read failed");
    tokio::time::sleep(Duration::from_millis(200)).await;
    feed.stop().await;

    assert_eq!(sink.0.lock().unwrap()[0].topic, MARKER);
    assert!(
        !spans.spans_named("feed.poll").is_empty(),
        "the feed records spans"
    );
    spans.assert_absent(&MARKER.to_string());
}
