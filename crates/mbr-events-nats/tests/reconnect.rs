//! T034: a server restart mid-consume. The loop keeps running, the health check reports
//! `Down("nats: reconnecting")` while the server is away and `Up` once it is back, and every
//! envelope published before and after the outage is acked exactly once.
//!
//! Needs Docker; run with `make test-integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_events_core::{Envelope, Publisher as _};
use mbr_events_nats::{ConnState, ConsumerSpec, NatsBus, StreamSpec};
use mbr_events_testkit::containers::restartable;
use mbr_events_testkit::events::{OrderPlaced, STREAM, SUBJECTS};
use mbr_events_testkit::util::unique_token;
use mbr_events_testkit::{Ack, AckRecorder, ScriptedHandler, Step};
use mbr_health::{HealthCheck as _, Readiness, Status};
use mbr_testkit::FakeClock;
use tokio::sync::oneshot;

const ACK_TIMEOUT: Duration = Duration::from_secs(20);
const RECONNECT_TIMEOUT: Duration = Duration::from_secs(60);

async fn wait_for_state(bus: &NatsBus, want: ConnState) {
    let mut watch = bus.connection().watch();
    tokio::time::timeout(RECONNECT_TIMEOUT, async {
        while *watch.borrow_and_update() != want {
            watch.changed().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("connection never reached {want:?}"));
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn consumer_survives_server_restart_without_losing_envelopes() {
    let server = restartable().await.expect("nats container");
    let clock = FakeClock::epoch();
    let bus = NatsBus::connect_with_clock(&server.config(), Arc::new(clock.clone()))
        .await
        .expect("connect");
    bus.ensure_stream(&StreamSpec::new(STREAM, SUBJECTS.iter().copied()))
        .await
        .expect("ensure stream");

    let token = unique_token();
    let subject = format!("tests.reconnect.{token}");
    let recorder = AckRecorder::new(bus.clone());
    let handler = ScriptedHandler::new([Step::Ack]);
    let durable = format!("reconnect-{token}");
    // Flag names are `&'static`; one leaked string per test run is fine.
    let flag: &'static str = Box::leak(format!("consumer:{durable}").into_boxed_str());
    let readiness = Readiness::flags(&[flag]);
    let spec = ConsumerSpec::builder(STREAM, durable)
        .filter(subject.clone())
        .max_deliver(5)
        .ack_wait(Duration::from_millis(500))
        .expires(Duration::from_millis(200))
        .drain_timeout(Duration::from_secs(5))
        .finish()
        .unwrap();
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let consumer = bus
        .consumer_loop(spec)
        .bus(recorder.clone())
        .handler::<OrderPlaced, _>(handler.clone())
        .readiness(readiness.clone())
        .finish();
    let task = tokio::spawn(consumer.run(async move {
        drop(stop_rx.await);
    }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(readiness.is_ready(), "consumer flag never set");

    // A: delivered and acked while the server is healthy.
    let a = Envelope::new(
        &clock,
        OrderPlaced {
            order_id: "a".into(),
            total_cents: 1,
        },
    )
    .with_subject(&subject);
    bus.publish(&a).await.unwrap();
    let acks = recorder
        .wait_for("before restart", a.id, 1, ACK_TIMEOUT)
        .await;
    assert_eq!(acks, [Ack::Ack]);

    // Server goes away: the connection reports reconnecting, the health check is Down.
    server.stop().await.expect("stop");
    wait_for_state(&bus, ConnState::Reconnecting).await;
    match bus.check().await {
        Status::Down(reason) => assert_eq!(reason.as_ref(), "nats: reconnecting"),
        other => panic!("health reported {other:?} while the server was stopped"),
    }

    // Back on the same port: the client reconnects and the loop reopens its consumer.
    server.start().await.expect("start");
    wait_for_state(&bus, ConnState::Connected).await;
    tokio::time::timeout(RECONNECT_TIMEOUT, async {
        while !matches!(bus.check().await, Status::Up) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("health never returned to Up");

    // B: published after the outage, consumed by the same loop.
    let b = Envelope::new(
        &clock,
        OrderPlaced {
            order_id: "b".into(),
            total_cents: 2,
        },
    )
    .with_subject(&subject);
    let published = tokio::time::timeout(RECONNECT_TIMEOUT, async {
        loop {
            if bus.publish(&b).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    assert!(published.is_ok(), "publish never succeeded after restart");
    let acks = recorder
        .wait_for("after restart", b.id, 1, ACK_TIMEOUT)
        .await;
    assert_eq!(acks, [Ack::Ack]);

    // Exactly once each, nothing lost or duplicated.
    assert_eq!(recorder.acks_for(a.id), [Ack::Ack]);
    assert_eq!(recorder.acks_for(b.id), [Ack::Ack]);
    assert_eq!(handler.call_count(), 2);

    drop(stop_tx);
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .expect("loop stopped")
        .expect("join")
        .expect("run");
    assert!(
        !readiness.is_ready(),
        "consumer flag still set after shutdown"
    );
}
