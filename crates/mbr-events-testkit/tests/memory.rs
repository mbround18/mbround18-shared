//! T016: the conformance suites against `Memory`.

use mbr_events_core::Memory;
use mbr_events_testkit::{consumer_loop_suite, publisher_suite, subscriber_suite};
use mbr_testkit::FakeClock;

#[tokio::test]
async fn memory_passes_publisher_suite() {
    let clock = FakeClock::epoch();
    let bus = Memory::new(clock.clone());
    publisher_suite(&bus, &clock, &bus).await;
}

#[tokio::test]
async fn memory_passes_subscriber_suite() {
    let clock = FakeClock::epoch();
    let bus = Memory::new(clock.clone());
    subscriber_suite(&bus, &clock, &bus).await;
    assert_eq!(
        bus.pending_count(),
        0,
        "every case acks or exhausts what it received"
    );
}

#[tokio::test]
async fn memory_passes_consumer_loop_suite() {
    let clock = FakeClock::epoch();
    let bus = Memory::new(clock.clone());
    consumer_loop_suite(&bus, &clock, &bus, &bus).await;
}
