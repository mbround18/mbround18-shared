//! T017: `MemoryJobQueue` passes the `JobQueue` contract.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_core::MemoryJobQueue;
use mbr_store_testkit::FakeClock;

mbr_store_testkit::job_queue_conformance!(|| async {
    let clock = FakeClock::epoch();
    (
        MemoryJobQueue::<serde_json::Value, _>::new(clock.clone()),
        clock,
    )
});
