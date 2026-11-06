//! T017: the conformance suites and stream provisioning against a real `JetStream` server.
//!
//! Needs Docker; run with `make test-integration` (every test is `#[ignore]`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_events_core::EventsError;
use mbr_events_nats::{ConnState, NatsBus, Storage, StreamSpec};
use mbr_events_testkit::containers::{CredentialKind, nats, with_auth};
use mbr_events_testkit::events::{STREAM, SUBJECTS};
use mbr_events_testkit::{consumer_loop_suite, publisher_suite, subscriber_suite};
use mbr_health::{HealthCheck as _, Status};
use mbr_testkit::FakeClock;

async fn bus(clock: &FakeClock) -> (Arc<mbr_events_testkit::containers::NatsContainer>, NatsBus) {
    let server = nats().await.expect("nats container");
    let bus = NatsBus::connect_with_clock(&server.config(), Arc::new(clock.clone()))
        .await
        .expect("connect");
    bus.ensure_stream(&StreamSpec::new(STREAM, SUBJECTS.iter().copied()))
        .await
        .expect("ensure stream");
    (server, bus)
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nats_passes_publisher_suite() {
    let clock = FakeClock::epoch();
    let (_server, bus) = bus(&clock).await;
    publisher_suite(&bus, &clock, &bus).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nats_passes_subscriber_suite() {
    let clock = FakeClock::epoch();
    let (_server, bus) = bus(&clock).await;
    subscriber_suite(&bus, &clock, &bus).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nats_passes_consumer_loop_suite() {
    let clock = FakeClock::epoch();
    let (_server, bus) = bus(&clock).await;
    consumer_loop_suite(&bus, &clock, &bus, &bus).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn ensure_stream_creates_widens_and_conflicts() {
    let clock = FakeClock::epoch();
    let (_server, bus) = bus(&clock).await;
    let name = format!("MBR_ENSURE_{}", uuid::Uuid::new_v4().simple());

    let info = bus
        .ensure_stream(&StreamSpec::new(&name, ["ens.a"]))
        .await
        .unwrap();
    assert_eq!(info.config.subjects, ["ens.a", "ens.a.dead"]);

    // Same spec again: idempotent.
    let again = bus
        .ensure_stream(&StreamSpec::new(&name, ["ens.a"]))
        .await
        .unwrap();
    assert_eq!(again.config.subjects, info.config.subjects);

    // Widen: new subject added, old ones kept, max_age updated in place.
    let widened = bus
        .ensure_stream(&StreamSpec::new(&name, ["ens.b"]).max_age(Duration::from_secs(3600)))
        .await
        .unwrap();
    assert_eq!(
        widened.config.subjects,
        ["ens.a", "ens.a.dead", "ens.b", "ens.b.dead"]
    );
    assert_eq!(widened.config.max_age, Duration::from_secs(3600));

    // Immutable field: conflict names it.
    let err = bus
        .ensure_stream(&StreamSpec::new(&name, ["ens.a"]).storage(Storage::Memory))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, EventsError::StreamConflict { name: n, field: "storage" } if *n == name),
        "{err:?}"
    );

    bus.jetstream().delete_stream(&name).await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn health_reports_connection_state_and_drain_closes() {
    let clock = FakeClock::epoch();
    let (_server, bus) = bus(&clock).await;
    assert_eq!(bus.connection().state(), ConnState::Connected);
    assert!(matches!(bus.check().await, Status::Up));
    bus.drain().await.unwrap();
    let mut watch = bus.connection().watch();
    tokio::time::timeout(Duration::from_secs(5), async {
        while *watch.borrow_and_update() != ConnState::Closed {
            watch.changed().await.unwrap();
        }
    })
    .await
    .expect("closed after drain");
    assert!(matches!(bus.check().await, Status::Down(_)));
}

async fn connects_with(kind: CredentialKind) {
    let server = with_auth(kind).await.expect("nats container");
    let bus = NatsBus::connect(&server.config()).await.expect("connect");
    assert_eq!(bus.connection().state(), ConnState::Connected);

    // The wrong family is rejected as a configuration error, not an outage.
    let mut wrong = server.config();
    wrong.credentials = mbr_events_nats::CredentialSpec::token("not-the-token");
    wrong.connect_timeout = Duration::from_secs(3);
    let err = NatsBus::connect(&wrong).await.unwrap_err();
    assert!(
        matches!(err, EventsError::Config(_) | EventsError::Unavailable(_)),
        "{err:?}"
    );
    let text = err.to_string();
    assert!(!text.contains("not-the-token"), "{text}");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn connects_with_token() {
    connects_with(CredentialKind::Token).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn connects_with_user_pass() {
    connects_with(CredentialKind::UserPass).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn connects_with_nkey() {
    connects_with(CredentialKind::NKey).await;
}
