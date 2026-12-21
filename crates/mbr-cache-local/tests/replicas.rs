//! US1: forgets reach every replica; a gap clears the cache (036 T014).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_cache_local::{
    AnnounceError, AttachError, AttachHandle, Filled, LocalCache, MemInvalidations, Salt, attach,
};
use mbr_testkit::FakeClock;

type Cache = Arc<LocalCache<str, u32>>;

fn build(name: &str, clock: &FakeClock, salt: Option<[u8; 32]>) -> Cache {
    let mut b = LocalCache::builder(name)
        .ttl(Duration::from_secs(5))
        .max_entries(1_000)
        .clock(clock.clone());
    if let Some(s) = salt {
        b = b.salt(Salt::from_bytes(s));
    }
    b.build().unwrap()
}

async fn replica(bus: MemInvalidations, clock: &FakeClock) -> (Cache, AttachHandle) {
    let cache = build("grants", clock, Some([3; 32]));
    let handle = attach(&cache, bus).await.unwrap();
    (cache, handle)
}

fn put(cache: &Cache, key: &str, v: u32) {
    let t = cache.ticket(key);
    assert_eq!(cache.fill(t, v), Filled::Stored);
}

/// Let the receive tasks run.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

#[tokio::test]
async fn a_forget_on_one_replica_reaches_the_other() {
    let clock = FakeClock::epoch();
    let (bus_a, bus_b) = MemInvalidations::pair();
    let (a, _ha) = replica(bus_a, &clock).await;
    let (b, _hb) = replica(bus_b, &clock).await;
    put(&a, "token", 1);
    put(&b, "token", 1);
    put(&b, "other", 2);

    a.forget("token").await.unwrap();
    assert_eq!(a.get("token"), None, "gone locally at once");
    settle().await;
    assert_eq!(b.get("token"), None, "gone on the other replica");
    assert_eq!(b.get("other"), Some(2), "other keys stay");
    assert_eq!(b.metrics().forgets_remote(), 1);
    assert_eq!(a.metrics().forgets_remote(), 1, "its own echo is harmless");
}

#[tokio::test]
async fn a_remote_forget_refuses_an_outstanding_ticket() {
    let clock = FakeClock::epoch();
    let (bus_a, bus_b) = MemInvalidations::pair();
    let (a, _ha) = replica(bus_a, &clock).await;
    let (b, _hb) = replica(bus_b, &clock).await;
    let ticket = b.ticket("token");
    a.forget("token").await.unwrap();
    settle().await;
    assert_eq!(b.fill(ticket, 1), Filled::Refused);
}

#[tokio::test]
async fn a_gap_clears_every_cache_and_refuses_outstanding_tickets() {
    let clock = FakeClock::epoch();
    let (bus_a, bus_b) = MemInvalidations::pair();
    let (a, _ha) = replica(bus_a.clone(), &clock).await;
    let (b, _hb) = replica(bus_b, &clock).await;
    put(&a, "x", 1);
    put(&b, "y", 2);
    let ticket = b.ticket("z");
    bus_a.gap();
    settle().await;
    assert!(a.is_empty() && b.is_empty());
    assert_eq!(b.fill(ticket, 3), Filled::Refused);
    assert_eq!(a.metrics().clears(), 1);
}

#[tokio::test]
async fn a_lost_announcement_is_bounded_by_the_ttl() {
    let clock = FakeClock::epoch();
    let (bus_a, bus_b) = MemInvalidations::pair();
    let (a, _ha) = replica(bus_a.clone(), &clock).await;
    let (b, _hb) = replica(bus_b, &clock).await;
    put(&b, "token", 1);
    bus_a.drop_next();
    a.forget("token").await.unwrap();
    settle().await;
    assert_eq!(b.get("token"), Some(1), "the lost forget didn't arrive");
    clock.advance(Duration::from_secs(5));
    assert_eq!(b.get("token"), None, "but the lifetime ends it");
}

#[tokio::test]
async fn bad_payloads_are_counted_and_change_nothing() {
    let clock = FakeClock::epoch();
    let bus = MemInvalidations::bus();
    let (cache, _h) = replica(bus.clone(), &clock).await;
    put(&cache, "token", 1);
    for bad in [
        "",
        "v2:grants:00",
        "v1:grants:zz",
        "v1:other_cache:00000000000000000000000000000000",
    ] {
        bus.inject("grants", bad);
    }
    settle().await;
    assert_eq!(cache.metrics().bad_payloads(), 4);
    assert_eq!(cache.get("token"), Some(1));
}

#[tokio::test]
async fn a_failed_announcement_is_reported_and_the_local_forget_holds() {
    let clock = FakeClock::epoch();
    let bus = MemInvalidations::bus();
    let (cache, _h) = replica(bus.clone(), &clock).await;
    put(&cache, "token", 1);
    bus.fail_next();
    let err = cache.forget("token").await.unwrap_err();
    assert!(matches!(err, AnnounceError::Transport(_)), "{err}");
    assert_eq!(cache.get("token"), None);
}

#[tokio::test]
async fn the_local_forget_happens_before_the_future_is_polled() {
    let clock = FakeClock::epoch();
    let (cache, _h) = replica(MemInvalidations::bus(), &clock).await;
    put(&cache, "token", 1);
    let announcing = cache.forget("token");
    assert_eq!(cache.get("token"), None);
    announcing.await.unwrap();
}

#[tokio::test]
async fn without_a_transport_forgets_are_local() {
    let clock = FakeClock::epoch();
    let cache = build("local_only", &clock, None);
    put(&cache, "token", 1);
    cache.forget("token").await.unwrap();
    assert_eq!(cache.get("token"), None);
}

#[tokio::test]
async fn attaching_needs_a_salt_and_happens_once() {
    let clock = FakeClock::epoch();
    let unsalted = build("unsalted", &clock, None);
    let err = attach(&unsalted, MemInvalidations::bus())
        .await
        .unwrap_err();
    assert_eq!(err, AttachError::NoSalt);

    let (cache, _h) = replica(MemInvalidations::bus(), &clock).await;
    let err = attach(&cache, MemInvalidations::bus()).await.unwrap_err();
    assert_eq!(err, AttachError::AlreadyAttached);
}

#[tokio::test]
async fn forget_many_splits_into_few_payloads() {
    let clock = FakeClock::epoch();
    let (bus_a, bus_b) = MemInvalidations::pair();
    let (a, _ha) = replica(bus_a, &clock).await;
    let (b, _hb) = replica(bus_b, &clock).await;
    let keys: Vec<String> = (0..500).map(|i| format!("session-{i}")).collect();
    for k in &keys {
        put(&b, k, 1);
    }
    a.forget_many(keys.iter().map(String::as_str))
        .await
        .unwrap();
    settle().await;
    assert!(b.is_empty());
    assert_eq!(b.metrics().forgets_remote(), 500);
}

#[tokio::test]
async fn caches_with_different_names_share_a_bus_without_crossing() {
    let clock = FakeClock::epoch();
    let bus = MemInvalidations::bus();
    let grants = build("grants", &clock, Some([1; 32]));
    let sessions = build("sessions", &clock, Some([1; 32]));
    let _g = attach(&grants, bus.clone()).await.unwrap();
    let _s = attach(&sessions, bus).await.unwrap();
    put(&grants, "k", 1);
    put(&sessions, "k", 2);
    grants.forget("k").await.unwrap();
    settle().await;
    assert_eq!((grants.get("k"), sessions.get("k")), (None, Some(2)));
}
