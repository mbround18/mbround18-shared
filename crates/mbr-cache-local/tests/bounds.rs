//! US3: lifetimes, the size bound, eviction order and counters (036 T009).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_cache_local::{ConfigError, LocalCache};
use mbr_testkit::FakeClock;

fn cache(clock: &FakeClock, max: usize) -> Arc<LocalCache<u64, u64>> {
    LocalCache::builder("bounds")
        .ttl(Duration::from_secs(5))
        .max_entries(max)
        .clock(clock.clone())
        .build()
        .unwrap()
}

fn put(cache: &LocalCache<u64, u64>, k: u64) {
    let t = cache.ticket(&k);
    cache.fill(t, k);
}

#[test]
fn an_entry_lives_exactly_its_ttl() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock, 10);
    put(&cache, 1);
    clock.advance(Duration::from_millis(4_999));
    assert_eq!(cache.get(&1), Some(1));
    clock.advance(Duration::from_millis(1));
    assert_eq!(cache.get(&1), None);
    assert!(cache.is_empty(), "an expired read drops the entry");
}

#[test]
fn the_bound_holds_and_the_oldest_goes_first() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock, 3);
    for k in 1..=3 {
        put(&cache, k);
        clock.advance(Duration::from_millis(10));
    }
    put(&cache, 4);
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.get(&1), None, "the oldest was evicted");
    assert_eq!((cache.get(&2), cache.get(&4)), (Some(2), Some(4)));
    assert_eq!(cache.metrics().evictions(), 1);
}

#[test]
fn expired_entries_go_before_live_ones() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock, 3);
    put(&cache, 1);
    put(&cache, 2);
    clock.advance(Duration::from_secs(4));
    put(&cache, 3);
    clock.advance(Duration::from_secs(2)); // 1 and 2 have expired; 3 is live
    put(&cache, 4);
    put(&cache, 5);
    assert_eq!(
        (cache.get(&3), cache.get(&4), cache.get(&5)),
        (Some(3), Some(4), Some(5))
    );
    assert_eq!(
        cache.metrics().evictions(),
        0,
        "only expired entries were dropped"
    );
}

#[test]
fn ten_thousand_fills_never_exceed_the_bound() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock, 64);
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..10_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        put(&cache, x % 500);
        clock.advance(Duration::from_millis(x % 3));
        assert!(cache.len() <= 64);
    }
}

#[tokio::test]
async fn counters_match_a_scripted_run() {
    let clock = FakeClock::epoch();
    let cache = cache(&clock, 10);
    assert_eq!(cache.get(&1), None);
    put(&cache, 1);
    assert_eq!(cache.get(&1), Some(1));
    let t = cache.ticket(&2);
    cache.forget(&2).await.unwrap();
    cache.fill(t, 2);
    cache.clear();
    let m = cache.metrics();
    assert_eq!(
        (
            m.hits(),
            m.misses(),
            m.forgets_local(),
            m.refused_fills(),
            m.clears()
        ),
        (1, 1, 1, 1, 1)
    );
}

#[test]
fn settings_are_checked() {
    let bad = |b: mbr_cache_local::LocalCacheBuilder<str, u8>| b.build().unwrap_err();
    let base = || {
        LocalCache::<str, u8>::builder("ok")
            .ttl(Duration::from_secs(1))
            .max_entries(1)
    };
    assert_eq!(
        bad(LocalCache::builder("Bad")
            .ttl(Duration::from_secs(1))
            .max_entries(1)),
        ConfigError::Name
    );
    assert_eq!(
        bad(LocalCache::builder("ok").max_entries(1)),
        ConfigError::Missing("ttl")
    );
    assert_eq!(
        bad(LocalCache::builder("ok").ttl(Duration::from_secs(1))),
        ConfigError::Missing("max_entries")
    );
    assert_eq!(bad(base().ttl(Duration::ZERO)), ConfigError::Ttl);
    assert_eq!(bad(base().max_entries(0)), ConfigError::MaxEntries);
    assert!(base().build().is_ok());
}
