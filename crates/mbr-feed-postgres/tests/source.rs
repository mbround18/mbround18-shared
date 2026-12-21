//! The core's source checks against `PgSource` (035 T028).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Event, fresh_db};
use mbr_feed_core::testkit::source_conformance;
use mbr_feed_postgres::PgSource;

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn pg_source_conforms() {
    let db = fresh_db("feed_source").await;
    let source = PgSource::<Event>::builder(db.pool.clone(), "events")
        .batch(4)
        .build()
        .unwrap();
    source_conformance(
        &source,
        |n| {
            let db = &db;
            async move {
                db.insert(&vec![0; n]).await;
            }
        },
        4,
    )
    .await;
}
