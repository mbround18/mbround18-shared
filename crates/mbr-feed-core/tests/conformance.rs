//! The source checks against `MemSource` (035 T028).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;

use mbr_feed_core::testkit::source_conformance;
use mbr_feed_core::{MemRow, MemSource};

#[tokio::test]
async fn mem_source_conforms() {
    let source = MemSource::<MemRow>::new().with_batch(4);
    let next = Cell::new(1);
    source_conformance(
        &source,
        |n| {
            for _ in 0..n {
                let id = next.get();
                next.set(id + 1);
                source.push(MemRow {
                    id,
                    at: source.now(),
                    topic: 0,
                });
            }
            std::future::ready(())
        },
        4,
    )
    .await;
}
