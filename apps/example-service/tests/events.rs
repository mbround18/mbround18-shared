//! `POST /orders` → `OrderPlaced` → mailer, in memory (spec 008 T039).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use example_service::events::{self, EventsState, MAILER_FLAG, OrderPlaced};
use mbr_events_core::{Event as _, Memory, boxed_publisher};
use mbr_events_nats::Bus;
use mbr_testkit::FakeClock;
use mbr_testkit_http::send_json;
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(5);

async fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !cond() {
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn order_is_published_and_the_mailer_acks_it() {
    let clock = Arc::new(FakeClock::epoch());
    let mem = Memory::new(clock.clone());
    let bus = Bus::Memory(mem.clone());
    let readiness = events::readiness();
    readiness.set("synced", true);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mailer = events::spawn_mailer(&bus, readiness.clone(), clock.clone(), async move {
        drop(stopped.await);
    })
    .unwrap();
    wait_until("mailer flag", || readiness.get(MAILER_FLAG)).await;
    assert!(readiness.is_ready(), "{:?}", readiness.unmet());

    let app = events::routes(EventsState {
        publisher: boxed_publisher(bus.clone()),
        clock,
        outbox: None,
    });
    let (status, body): (_, Value) = send_json(
        &app,
        "POST",
        "/orders",
        &json!({ "order_id": "o-1", "total_cents": 1250 }),
    )
    .await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["duplicate"], false);
    let published = mem.published_matching(OrderPlaced::SUBJECT);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].envelope.id.to_string(), body["id"]);

    // A zero total is a permanent failure: dead-lettered after the first attempt.
    let (status, _body): (_, Value) = send_json(
        &app,
        "POST",
        "/orders",
        &json!({ "order_id": "o-2", "total_cents": 0 }),
    )
    .await;
    assert_eq!(status, 202);
    wait_until("dead letter", || !mem.dead_letters().is_empty()).await;
    assert_eq!(mem.dead_letters().len(), 1);

    let (status, body): (_, Value) = send_json(
        &app,
        "POST",
        "/orders",
        &json!({ "order_id": "", "total_cents": 1 }),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["code"], "invalid_order");

    stop.send(()).unwrap();
    tokio::time::timeout(WAIT, mailer)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        !readiness.get(MAILER_FLAG),
        "flag cleared when the loop stops"
    );
}
