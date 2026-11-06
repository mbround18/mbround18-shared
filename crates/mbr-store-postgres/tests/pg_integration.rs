//! T022/T029: `PgStore` against a real Postgres (`make test-integration`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_config::types::DatabaseConfig;
use mbr_health::{HealthCheck, Status};
use mbr_store_postgres::{Migrator, PgStore, ResultExt as _, SchemaHarness, StoreError, migrate};
use mbr_store_testkit::containers;
use secrecy::SecretString;

static MIGRATOR: Migrator = migrate!("tests/migrations");

const IGNORE: &str = "needs Docker; run via `make test-integration`";

/// The `Arc<Postgres>` must outlive the store: dropping the last handle stops the container.
async fn cfg() -> (Arc<containers::Postgres>, DatabaseConfig) {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    (pg, cfg)
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn pool_connections_run_as_the_app_role() {
    let (_pg, cfg) = cfg().await;
    let store = PgStore::builder(cfg)
        .migrator(&MIGRATOR)
        .connect()
        .await
        .unwrap();
    let who: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(who, "app");
    let owner: String = sqlx::query_scalar(
        "SELECT tableowner::text FROM pg_tables WHERE tablename = '_sqlx_migrations'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(
        owner, "postgres",
        "migrations ran as the owner, not the app role"
    );
    assert!(format!("{store:?}").contains("app_role: Some(\"app\")"));
    assert!(!format!("{store:?}").contains("postgres:postgres@"));
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn unknown_role_is_config_without_the_url() {
    let (_pg, mut c) = cfg().await;
    c.app_role = Some("no_such_role".into());
    let err = PgStore::connect(c).await.unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, StoreError::Config(_)), "{err:?}");
    assert!(text.contains("no_such_role"), "{text}");
    assert!(!text.contains("postgres:postgres@"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn plaintext_to_a_remote_host_is_refused_before_connecting() {
    let c = DatabaseConfig::new(SecretString::from(
        "postgres://u:hunter2@host.invalid:5432/db?sslmode=disable",
    ));
    let err = PgStore::connect(c).await.unwrap_err();
    assert!(matches!(err, StoreError::Config(_)), "{err:?}");
    let text = err.to_string();
    assert!(
        text.contains("host.invalid") && !text.contains("hunter2"),
        "{text}"
    );
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn health_up_then_down_when_the_pool_closes() {
    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    assert_eq!(store.name(), "postgres");
    assert_eq!(store.check().await, Status::Up);
    store.pool().close().await;
    assert_eq!(
        store.check().await,
        Status::Down("postgres: unavailable".into())
    );
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn duplicate_insert_is_409() {
    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    let harness = SchemaHarness::new(&store).await.unwrap();
    harness.migrate(&MIGRATOR).await.unwrap();
    sqlx::query("INSERT INTO widgets (id, name) VALUES (1, 'a')")
        .execute(harness.pool())
        .await
        .unwrap();
    let err = sqlx::query("INSERT INTO widgets (id, name) VALUES (2, 'a')")
        .execute(harness.pool())
        .await
        .classify()
        .unwrap_err();
    assert!(
        matches!(&err, StoreError::Conflict { constraint: Some(c) } if c == "widgets_name_key"),
        "{err:?}"
    );
    assert_eq!(
        mbr_errors::ApiError::from(err).status(),
        http::StatusCode::CONFLICT
    );
    harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn schema_harnesses_are_isolated_and_cleaned_up() {
    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    let a = SchemaHarness::new(&store).await.unwrap();
    let b = SchemaHarness::new(&store).await.unwrap();
    assert_ne!(a.schema(), b.schema());
    a.migrate(&MIGRATOR).await.unwrap();
    b.migrate(&MIGRATOR).await.unwrap();
    for h in [&a, &b] {
        sqlx::query("INSERT INTO widgets (id, name) VALUES (1, 'same')")
            .execute(h.pool())
            .await
            .unwrap();
        let who: String = sqlx::query_scalar("SELECT current_user")
            .fetch_one(h.pool())
            .await
            .unwrap();
        assert_eq!(who, "app");
    }
    let schema_a = a.schema().to_owned();
    a.teardown().await.unwrap();
    drop(b);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.schemata WHERE schema_name LIKE 'mbr_test_%'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(left, 0, "{schema_a} or its sibling leaked");
}

#[test]
fn ignore_reason_is_shared() {
    assert!(IGNORE.contains("Docker"));
}
