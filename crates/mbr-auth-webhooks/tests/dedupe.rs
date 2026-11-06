//! T069: `MemoryDedupe` bounds, TTL and clipping.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroUsize;
use std::time::{Duration, SystemTime};

use mbr_auth_webhooks::{DeliveryDedupe, MAX_DELIVERY_ID_LEN, MemoryDedupe};

fn t0() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

#[tokio::test]
async fn first_sighting_is_new_and_the_second_is_a_duplicate() {
    let d = MemoryDedupe::new();
    assert!(d.is_empty());
    assert!(!d.seen("d1", t0()).await.unwrap());
    assert!(d.seen("d1", t0() + Duration::from_secs(1)).await.unwrap());
    assert!(!d.seen("d2", t0()).await.unwrap());
    assert_eq!(d.len(), 2);
}

#[tokio::test]
async fn an_id_expires_after_the_ttl() {
    let d = MemoryDedupe::with(MemoryDedupe::DEFAULT_CAPACITY, Duration::from_hours(24));
    assert!(!d.seen("d1", t0()).await.unwrap());
    assert!(d.seen("d1", t0() + Duration::from_hours(23)).await.unwrap());
    assert!(
        !d.seen("d1", t0() + Duration::from_hours(24)).await.unwrap(),
        "at the TTL the id is new again"
    );
    assert!(
        d.seen("d1", t0() + Duration::from_hours(25)).await.unwrap(),
        "re-recorded"
    );
}

#[tokio::test]
async fn capacity_evicts_the_least_recently_seen_id() {
    let d = MemoryDedupe::with(NonZeroUsize::new(2).unwrap(), Duration::from_hours(24));
    assert!(!d.seen("a", t0()).await.unwrap());
    assert!(!d.seen("b", t0()).await.unwrap());
    assert!(d.seen("a", t0()).await.unwrap(), "a is now most recent");
    assert!(!d.seen("c", t0()).await.unwrap(), "evicts b");
    assert_eq!(d.len(), 2);
    assert!(d.seen("c", t0()).await.unwrap(), "c is still remembered");
    assert!(!d.seen("b", t0()).await.unwrap(), "b was evicted");
    assert!(
        !d.seen("a", t0()).await.unwrap(),
        "re-recording b evicted a"
    );
}

#[tokio::test]
async fn expired_ids_are_purged_lazily() {
    let d = MemoryDedupe::with(NonZeroUsize::new(100).unwrap(), Duration::from_secs(60));
    for i in 0..10 {
        assert!(!d.seen(&format!("old-{i}"), t0()).await.unwrap());
    }
    assert_eq!(d.len(), 10);
    assert!(
        !d.seen("fresh", t0() + Duration::from_secs(60))
            .await
            .unwrap()
    );
    assert_eq!(d.len(), 1, "the ten expired ids were dropped");
}

#[tokio::test]
async fn long_ids_are_clipped_before_comparison() {
    let d = MemoryDedupe::new();
    let base = "x".repeat(MAX_DELIVERY_ID_LEN);
    assert!(!d.seen(&format!("{base}-one"), t0()).await.unwrap());
    assert!(
        d.seen(&format!("{base}-two"), t0()).await.unwrap(),
        "same first {MAX_DELIVERY_ID_LEN} chars → same id"
    );
    assert!(
        !d.seen(&base[1..], t0()).await.unwrap(),
        "a shorter id is distinct"
    );
}

#[tokio::test]
async fn default_bounds_are_as_documented() {
    assert_eq!(MemoryDedupe::DEFAULT_CAPACITY.get(), 10_000);
    assert_eq!(MemoryDedupe::DEFAULT_TTL, Duration::from_hours(24));
    let d = MemoryDedupe::default();
    assert!(!d.seen("x", t0()).await.unwrap());
}
