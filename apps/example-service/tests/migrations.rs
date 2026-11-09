//! The capture migrations copied into `./migrations` (spec 015, T054): the copies match their
//! crates, and the whole chain applies twice against Postgres (`make integration`; containers
//! labelled `org.mbround18.shared=test`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

/// `(copy, crate original)`, relative to the workspace root.
const COPIES: [(&str, &str); 5] = [
    (
        "0003_mbr_tenancy.sql",
        "crates/mbr-tenancy/migrations/1501_mbr_tenancy.sql",
    ),
    (
        "0004_mbr_people.sql",
        "crates/mbr-people/migrations/1502_mbr_people.sql",
    ),
    (
        "0005_mbr_encounters.sql",
        "crates/mbr-encounters/migrations/1503_mbr_encounters.sql",
    ),
    (
        "0006_mbr_gatherings.sql",
        "crates/mbr-gatherings/migrations/1504_mbr_gatherings.sql",
    ),
    (
        "0007_mbr_annotations.sql",
        "crates/mbr-annotations/migrations/1505_mbr_annotations.sql",
    ),
];

#[test]
fn each_copy_is_its_crate_migration_after_the_header() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = app.join("../..");
    for (copy, original) in COPIES {
        let copy_text = std::fs::read_to_string(app.join("migrations").join(copy)).unwrap();
        let original_text = std::fs::read_to_string(root.join(original)).unwrap();
        assert!(copy_text.contains(original), "{copy} names its original");
        assert!(
            copy_text.ends_with(&original_text),
            "{copy} drifted from {original}: copy it again"
        );
    }
}

#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn the_chain_applies_twice() {
    use mbr_config::types::DatabaseConfig;
    use mbr_store_postgres::{PgStore, SchemaHarness};

    let pg = mbr_store_testkit::containers::postgres()
        .await
        .expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 2;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    harness
        .migrate(&example_service::db::MIGRATOR)
        .await
        .expect("migrate");
    harness
        .migrate(&example_service::db::MIGRATOR)
        .await
        .expect("migrate again");
}
