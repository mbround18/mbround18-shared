//! T020: `PgPersonStore` passes the conformance cases on a real Postgres (`make integration`;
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
use mbr_people::{MIGRATOR, PgPersonStore};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;
use support::cases;

#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn conformance() {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    let store = PgStore::connect(cfg).await.expect("connect");
    let fresh = || async {
        let harness = SchemaHarness::new(&store).await.expect("schema");
        harness.migrate(&MIGRATOR).await.expect("migrate");
        harness.migrate(&MIGRATOR).await.expect("migrate again");
        let s = PgPersonStore::new(harness.pool().clone());
        (harness, s)
    };
    let (_h1, s) = fresh().await;
    cases::round_trip(&s).await;
    let (_h2, s) = fresh().await;
    cases::code_has_one_owner(&s).await;
    let (_h3, s) = fresh().await;
    cases::suggest_merge_dismiss(&s).await;
    let (_h4, s) = fresh().await;
    cases::merge_moves_codes(&s).await;
    let (_h5, s) = fresh().await;
    cases::personal_data(&s).await;
}
