//! T049: leases contend on a real `JetStream` KV bucket; switches follow `set`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_events_nats::{Kv as _, Lease, NatsBus, Switches};
use mbr_events_testkit::containers;
use mbr_events_testkit::util::unique_token;
use mbr_testkit::{Clock, FakeClock};

const TTL: Duration = Duration::from_secs(30);

#[tokio::test]
#[ignore = "needs Docker"]
async fn leases_contend_release_and_expire() {
    let server = containers::nats().await.unwrap();
    let bus = NatsBus::connect(&server.config()).await.unwrap();
    let kv = bus
        .ensure_kv(&format!("LEASES_{}", unique_token()), TTL * 2)
        .await
        .unwrap();
    let fake = FakeClock::epoch();
    let clock: Arc<dyn Clock> = Arc::new(fake.clone());

    let first = Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
        .await
        .unwrap()
        .expect("first acquires");
    assert!(
        Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
            .await
            .unwrap()
            .is_none()
    );

    // Release hands the key over immediately.
    first.release().await.unwrap();
    let mut second = Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
        .await
        .unwrap()
        .expect("acquires after release");
    second.renew().await.unwrap();

    // Expiry (by the acquirer's clock) lets a third contender take over via CAS.
    fake.advance(TTL + Duration::from_secs(1));
    let third = Lease::acquire(kv.clone(), "worker", TTL, clock)
        .await
        .unwrap()
        .expect("takes over an expired lease");
    assert_ne!(third.holder(), second.holder());
    assert!(second.renew().await.is_err(), "loser learns on renew");
    second.release().await.unwrap();
    assert_eq!(
        kv.get("worker").await.unwrap().unwrap().revision,
        third.revision()
    );

    // Bad keys are configuration errors, not panics.
    let err = kv.get("bad key").await.unwrap_err();
    assert!(
        matches!(err, mbr_events_core::EventsError::Config(_)),
        "{err:?}"
    );
    third.release().await.unwrap();
    bus.drain().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn switches_follow_set() {
    let server = containers::nats().await.unwrap();
    let bus = NatsBus::connect(&server.config()).await.unwrap();
    let kv = bus
        .ensure_kv(&format!("FLAGS_{}", unique_token()), Duration::ZERO)
        .await
        .unwrap();
    Switches::set(&kv, "beta", false).await.unwrap();
    let (switches, task) = Switches::watch(&kv).await.unwrap();
    assert!(!switches.is_enabled("beta"));
    let mut rx = switches.subscribe();

    Switches::set(&kv, "beta", true).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !switches.is_enabled("beta") {
            rx.changed().await.unwrap();
        }
    })
    .await
    .expect("watch observed the change");

    let loaded = Switches::load(&kv).await.unwrap();
    assert!(loaded.is_enabled("beta"));
    assert_eq!(loaded.snapshot().len(), 1);
    task.abort();
    bus.drain().await.unwrap();
}
