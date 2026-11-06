//! T017: `MemoryKv` passes the `KvStore` contract.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_core::MemoryKv;
use mbr_store_testkit::FakeClock;

mbr_store_testkit::kv_conformance!(|| async {
    let clock = FakeClock::epoch();
    (MemoryKv::<serde_json::Value, _>::new(clock.clone()), clock)
});
