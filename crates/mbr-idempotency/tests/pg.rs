//! T024: the store-level conformance cases and concurrent claims against `PgIdempotencyStore`
//! on a real Postgres (`make integration`; containers labelled `org.mbround18.shared=test`).
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    unreachable_pub
)]

#[path = "support/cases.rs"]
mod cases;

use std::sync::Arc;

use mbr_config::types::DatabaseConfig;
use mbr_idempotency::{Claim, IdempotencyStore, MIGRATOR, PgIdempotencyStore};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;

/// Keeps the container, the store and the schema alive while a test runs.
struct Keep {
    _pg: Arc<containers::Postgres>,
    _store: PgStore,
    _harness: SchemaHarness,
}

async fn setup() -> (Keep, PgIdempotencyStore) {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 16;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    harness.migrate(&MIGRATOR).await.expect("migrate");
    // The SQL is idempotent: a second run over the same schema is a no-op.
    harness.migrate(&MIGRATOR).await.expect("migrate again");
    let idem = PgIdempotencyStore::new(harness.pool().clone());
    (
        Keep {
            _pg: pg,
            _store: store,
            _harness: harness,
        },
        idem,
    )
}

#[tokio::test]
#[ignore = "needs Docker; run via `make integration`"]
async fn pg_store_conforms() {
    let (_keep, store) = setup().await;
    cases::all(&store).await;
}

#[tokio::test]
#[ignore = "needs Docker; run via `make integration`"]
async fn concurrent_claims_on_one_key_yield_exactly_one_fresh() {
    let (_keep, store) = setup().await;
    let key = cases::rk("p", "race");
    let tasks: Vec<_> = (0..16)
        .map(|_| {
            let (store, key) = (store.clone(), key.clone());
            tokio::spawn(async move {
                store
                    .claim(&key, cases::fp("a"), cases::t0(), cases::LEASE, cases::TTL)
                    .await
                    .unwrap()
            })
        })
        .collect();
    let mut fresh = 0;
    for t in tasks {
        match t.await.unwrap() {
            Claim::Fresh => fresh += 1,
            Claim::InFlight => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(fresh, 1);
}
