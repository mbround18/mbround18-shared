//! T040: the outbox against a real Postgres (`make test-integration`), publishing into the
//! `Memory` bus with a `FakeClock`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mbr_config::types::DatabaseConfig;
use mbr_events_core::{Envelope, Event, Memory};
use mbr_events_outbox::{
    MIGRATOR, MISSING_TABLE, Outbox, OutboxHealth, OutboxState, RelayConfig, relay_once,
    spawn_relay,
};
use mbr_events_testkit::events::Ping;
use mbr_events_testkit::util::published_with_id;
use mbr_events_testkit::{OutboxDriver, RelayOutcome, RowState, outbox_suite};
use mbr_health::testkit::assert_check_contract;
use mbr_health::{HealthCheck, Status};
use mbr_store_postgres::{PgStore, SchemaHarness, StoreError};
use mbr_store_testkit::containers;
use mbr_testkit::{Clock, FakeClock};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Keeps the container, the store and the schema alive while a test runs.
struct Keep {
    _pg: Arc<containers::Postgres>,
    _store: PgStore,
    harness: SchemaHarness,
}

struct PgDriver {
    pool: PgPool,
    bus: Memory,
    clock: FakeClock,
}

async fn setup(migrate: bool) -> (Keep, PgDriver) {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 8;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    if migrate {
        harness.migrate(&MIGRATOR).await.expect("migrate");
    }
    let clock = FakeClock::epoch();
    let driver = PgDriver {
        pool: harness.pool().clone(),
        bus: Memory::new(clock.clone()),
        clock,
    };
    (
        Keep {
            _pg: pg,
            _store: store,
            harness,
        },
        driver,
    )
}

impl OutboxDriver for PgDriver {
    async fn enqueue<T: Event>(&self, env: &Envelope<T>, commit: bool) -> Uuid {
        let mut tx = self.pool.begin().await.unwrap();
        let id = Outbox::enqueue(&mut tx, env).await.unwrap();
        if commit {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        id
    }

    async fn relay_once(&self, batch_size: u32, max_attempts: u32) -> RelayOutcome {
        let cfg = RelayConfig {
            batch_size,
            max_attempts,
            ..RelayConfig::default()
        };
        let r = relay_once(&self.pool, &self.bus, &cfg, &self.clock)
            .await
            .unwrap();
        RelayOutcome {
            sent: r.sent,
            failed: r.failed,
            remaining: r.remaining,
        }
    }

    async fn pending(&self) -> u64 {
        let mut conn = self.pool.acquire().await.unwrap();
        Outbox::pending_count(&mut conn).await.unwrap()
    }

    async fn row(&self, id: Uuid) -> RowState {
        let mut conn = self.pool.acquire().await.unwrap();
        let row = Outbox::get(&mut conn, id).await.unwrap();
        RowState {
            state: row.state().as_str(),
            attempts: u32::try_from(row.attempts).unwrap(),
            last_error: row.last_error,
            next_attempt_at: row.next_attempt_at.into(),
        }
    }
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn outbox_suite_on_postgres() {
    let (keep, d) = setup(true).await;
    outbox_suite(&d, &d.bus, &d.clock).await;
    keep.harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn waker_triggers_immediate_pass() {
    let (keep, d) = setup(true).await;
    let cfg = RelayConfig {
        poll_interval: Duration::from_secs(3600),
        ..RelayConfig::default()
    };
    let shutdown = CancellationToken::new();
    let clock: Arc<dyn Clock> = Arc::new(d.clock.clone());
    let (relay, waker) = spawn_relay(
        d.pool.clone(),
        Arc::new(d.bus.clone()),
        cfg,
        clock,
        shutdown.clone(),
    );
    let id = d
        .enqueue(&Envelope::new(&d.clock, Ping { seq: 1 }), true)
        .await;
    waker.wake();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while published_with_id(&d.bus.published(), id).is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "waker did not trigger a pass within 10s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(d.row(id).await.state, "sent");
    // Rows enqueued just before shutdown go out in the final pass.
    let late = d
        .enqueue(&Envelope::new(&d.clock, Ping { seq: 2 }), true)
        .await;
    shutdown.cancel();
    relay.await.unwrap();
    assert_eq!(published_with_id(&d.bus.published(), late).len(), 1);
    keep.harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn health_degraded_over_threshold() {
    let (keep, d) = setup(true).await;
    let health = OutboxHealth::new(d.pool.clone(), 0);
    assert_check_contract(&health).await;
    assert_eq!(health.name(), "outbox");
    assert_eq!(health.check().await, Status::Up);
    d.enqueue(&Envelope::new(&d.clock, Ping { seq: 1 }), true)
        .await;
    assert_eq!(
        health.check().await,
        Status::Degraded("outbox: backlog 1".into())
    );
    assert_eq!(d.relay_once(100, 10).await.sent, 1);
    assert_eq!(health.check().await, Status::Up);
    assert!(format!("{health:?}").contains("threshold: 0"));
    keep.harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn missing_table_is_named() {
    let (keep, d) = setup(false).await;
    let mut tx = d.pool.begin().await.unwrap();
    let err = Outbox::enqueue(&mut tx, &Envelope::new(&d.clock, Ping { seq: 1 }))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, StoreError::Other(e) if e.to_string() == MISSING_TABLE),
        "{err:?}"
    );
    drop(tx);
    let err = relay_once(&d.pool, &d.bus, &RelayConfig::default(), &d.clock)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("migration 0001"), "{err}");
    let health = OutboxHealth::new(d.pool.clone(), 10);
    assert!(
        matches!(health.check().await, Status::Down(m) if m.contains("mbr_outbox missing")),
        "health did not report the missing table"
    );
    keep.harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn duplicate_ids_conflict_and_purge_removes_sent_rows() {
    let (keep, d) = setup(true).await;
    let env = Envelope::new(&d.clock, Ping { seq: 1 });
    let id = d.enqueue(&env, true).await;
    let mut tx = d.pool.begin().await.unwrap();
    let err = Outbox::enqueue(&mut tx, &env).await.unwrap_err();
    assert!(matches!(err, StoreError::Conflict { .. }), "{err:?}");
    drop(tx);

    assert_eq!(d.relay_once(100, 10).await.sent, 1);
    let mut conn = d.pool.acquire().await.unwrap();
    let row = Outbox::get(&mut conn, id).await.unwrap();
    assert_eq!(row.state(), OutboxState::Sent);
    assert!(!format!("{row:?}").contains("seq"), "{row:?}");
    let sent_at = row.sent_at.unwrap();
    assert_eq!(
        Outbox::purge_sent_before(&mut conn, sent_at).await.unwrap(),
        0,
        "cutoff is exclusive"
    );
    assert_eq!(
        Outbox::purge_sent_before(&mut conn, sent_at + chrono::Duration::seconds(1))
            .await
            .unwrap(),
        1
    );
    assert!(matches!(
        Outbox::get(&mut conn, id).await.unwrap_err(),
        StoreError::NotFound
    ));
    drop(conn);
    keep.harness.teardown().await.unwrap();
}
