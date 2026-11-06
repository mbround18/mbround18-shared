//! T018: `MemoryCache` passes the `Cache` contract.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_cache_redis::MemoryCache;
use mbr_store_testkit::FakeClock;

mbr_store_testkit::cache_conformance!(|| async {
    let clock = FakeClock::epoch();
    (MemoryCache::new("svc", clock.clone()).unwrap(), clock)
});
