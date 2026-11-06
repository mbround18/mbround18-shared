//! T034: a server restart mid-consume. The loop keeps running, the health check reports
//! `Down("nats: reconnecting")` while the server is away and `Up` once it is back, and every
//! envelope published before and after the outage is acked exactly once.
//!
//! Needs Docker; run with `make test-integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_config::types::DatabaseConfig;
use mbr_events_core::{Backoff, Envelope, Publisher as _};
use mbr_events_nats::{ConnState, ConsumerSpec, NatsBus, StreamSpec};
use mbr_events_outbox::{MIGRATOR, Outbox, OutboxState, RelayConfig, spawn_relay};
use mbr_events_testkit::containers::restartable;
use mbr_events_testkit::events::{OrderPlaced, STREAM, SUBJECTS};
use mbr_events_testkit::util::unique_token;
use mbr_events_testkit::{Ack, AckRecorder, ScriptedHandler, Step};
use mbr_health::{HealthCheck as _, Readiness, Status};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_testkit::{Clock, FakeClock, SystemClock};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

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

/// A migrated outbox schema on a shared Postgres container; dropped on `teardown`.
struct OutboxDb {
    _pg: Arc<mbr_store_testkit::containers::Postgres>,
    _store: PgStore,
    harness: SchemaHarness,
}

impl OutboxDb {
    async fn migrated() -> Self {
        let pg = mbr_store_testkit::containers::postgres()
            .await
            .expect("postgres container");
        let mut cfg = DatabaseConfig::new(pg.url.clone());
        cfg.owner_url = Some(pg.owner_url.clone());
        cfg.app_role = Some(pg.app_role.clone());
        cfg.max_connections = 8;
        let store = PgStore::connect(cfg).await.expect("connect postgres");
        let harness = SchemaHarness::new(&store).await.expect("schema");
        harness.migrate(&MIGRATOR).await.expect("migrate outbox");
        Self {
            _pg: pg,
            _store: store,
            harness,
        }
    }
}

type ConsumerTask = tokio::task::JoinHandle<mbr_events_core::Result<()>>;

/// An acking `OrderPlaced` consumer on `subject`, recorded through an [`AckRecorder`].
fn start_consumer(
    bus: &NatsBus,
    subject: &str,
    durable: &str,
) -> (
    AckRecorder<NatsBus>,
    ScriptedHandler,
    oneshot::Sender<()>,
    ConsumerTask,
) {
    let recorder = AckRecorder::new(bus.clone());
    let handler = ScriptedHandler::new([Step::Ack]);
    let spec = ConsumerSpec::builder(STREAM, durable)
        .filter(subject)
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
        .finish();
    let task = tokio::spawn(consumer.run(async move {
        drop(stop_rx.await);
    }));
    (recorder, handler, stop_tx, task)
}

/// Poll `id` until `done` holds; `done` may assert invariants on the way.
async fn wait_row(
    pool: &sqlx::PgPool,
    id: uuid::Uuid,
    what: &str,
    mut done: impl FnMut(&mbr_events_outbox::OutboxRow) -> bool,
) {
    tokio::time::timeout(RECONNECT_TIMEOUT, async {
        loop {
            let mut conn = pool.acquire().await.unwrap();
            let row = Outbox::get(&mut conn, id).await.unwrap();
            drop(conn);
            if done(&row) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

/// T046: the outbox relay publishing into NATS across a server restart. Rows enqueued while the
/// server is away stay pending (attempts climb, nothing is lost) and are delivered exactly once
/// after it returns.
#[tokio::test]
#[ignore = "needs Docker"]
async fn relay_survives_nats_restart() {
    let server = restartable().await.expect("nats container");
    let db = OutboxDb::migrated().await;
    let pool = db.harness.pool().clone();

    let clock = FakeClock::epoch();
    let bus = NatsBus::connect_with_clock(&server.config(), Arc::new(clock.clone()))
        .await
        .expect("connect nats");
    bus.ensure_stream(&StreamSpec::new(STREAM, SUBJECTS.iter().copied()))
        .await
        .expect("ensure stream");

    let token = unique_token();
    let subject = format!("tests.outbox.{token}");
    let (recorder, handler, stop_tx, consumer_task) =
        start_consumer(&bus, &subject, &format!("outbox-{token}"));

    let relay_cfg = RelayConfig {
        poll_interval: Duration::from_millis(200),
        publish_timeout: Duration::from_secs(2),
        backoff: Backoff::new(vec![Duration::from_millis(500)]).unwrap(),
        max_attempts: 1_000,
        ..RelayConfig::default()
    };
    let shutdown = CancellationToken::new();
    let relay_clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let (relay, waker) = spawn_relay(
        pool.clone(),
        Arc::new(bus.clone()),
        relay_cfg,
        relay_clock,
        shutdown.clone(),
    );

    let enqueue = |order_id: &str| {
        let env = Envelope::new(
            &clock,
            OrderPlaced {
                order_id: order_id.into(),
                total_cents: 1,
            },
        )
        .with_subject(&subject);
        let pool = pool.clone();
        async move {
            let mut tx = pool.begin().await.unwrap();
            let id = Outbox::enqueue(&mut tx, &env).await.unwrap();
            tx.commit().await.unwrap();
            id
        }
    };

    // A: relayed and consumed while the server is healthy.
    let a = enqueue("a").await;
    waker.wake();
    assert_eq!(
        recorder.wait_for("before restart", a, 1, ACK_TIMEOUT).await,
        [Ack::Ack]
    );
    wait_row(&pool, a, "row a sent", |r| r.state() == OutboxState::Sent).await;

    // Server goes away: B stays pending while the relay keeps retrying.
    server.stop().await.expect("stop");
    wait_for_state(&bus, ConnState::Reconnecting).await;
    let b = enqueue("b").await;
    waker.wake();
    wait_row(&pool, b, "row b attempted while the server was down", |r| {
        assert_eq!(r.state(), OutboxState::Pending, "row b left pending state");
        r.attempts >= 1
    })
    .await;

    // Back on the same port: the pending row is delivered once.
    server.start().await.expect("start");
    wait_for_state(&bus, ConnState::Connected).await;
    assert_eq!(
        recorder
            .wait_for("after restart", b, 1, RECONNECT_TIMEOUT)
            .await,
        [Ack::Ack]
    );
    wait_row(&pool, b, "row b sent", |r| r.state() == OutboxState::Sent).await;

    // Settle, then prove nothing was duplicated.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(recorder.acks_for(a), [Ack::Ack]);
    assert_eq!(recorder.acks_for(b), [Ack::Ack]);
    assert_eq!(handler.call_count(), 2);

    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(10), relay)
        .await
        .expect("relay stopped")
        .expect("relay join");
    drop(stop_tx);
    tokio::time::timeout(Duration::from_secs(10), consumer_task)
        .await
        .expect("loop stopped")
        .expect("join")
        .expect("run");
    db.harness.teardown().await.unwrap();
}
