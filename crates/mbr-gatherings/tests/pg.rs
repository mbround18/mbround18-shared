//! T034: `PgGatheringStore` passes the conformance cases on a real Postgres (`make integration`;
//! containers labelled `org.mbround18.shared=test`).
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    unreachable_pub
)]

mod support {
    pub mod cases;
}

use mbr_config::types::DatabaseConfig;
use mbr_gatherings::{MIGRATOR, PgGatheringStore};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;

#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn conformance() {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    harness.migrate(&MIGRATOR).await.expect("migrate");
    harness.migrate(&MIGRATOR).await.expect("migrate again");
    support::cases::round_trip(&PgGatheringStore::new(harness.pool().clone())).await;
}
