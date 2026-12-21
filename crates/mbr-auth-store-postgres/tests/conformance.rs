//! T054: both store conformance suites against a Dockerised Postgres 17.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_auth_store_postgres::testing;
use mbr_auth_testkit::{passkey_store_conformance, session_store_conformance};

session_store_conformance!(sessions, testing::fresh_store());
passkey_store_conformance!(passkeys, testing::fresh_store());

#[cfg(feature = "server")]
mbr_auth_testkit::grant_store_conformance!(grants, testing::fresh_grant_store());

#[cfg(feature = "server")]
#[tokio::test]
async fn grant_store_health_and_migrations() {
    use mbr_health::{HealthCheck as _, Status};
    let store = testing::fresh_grant_store().await.unwrap();
    mbr_health::testkit::assert_check_contract(&store).await;
    assert_eq!(store.check().await, Status::Up);
    store.migrate().await.expect("migrating twice is a no-op");
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables WHERE table_name LIKE 'authz\\_%'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(tables, 5);
}
