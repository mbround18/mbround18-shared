//! T021: `SqliteStore` migrates, detects drift, stops at a version, classifies conflicts and
//! reports health, all offline.
#![cfg(feature = "sqlite")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_health::{HealthCheck, Status};
use mbr_store_postgres::sqlx::migrate::{Migration, MigrationType, Migrator};
use mbr_store_postgres::sqlx::{AssertSqlSafe, SqlSafeStr as _};
use mbr_store_postgres::{ResultExt as _, SqliteStore, StoreError, migrate};

static MIGRATOR: Migrator = migrate!("tests/migrations");

async fn columns(store: &SqliteStore) -> Vec<String> {
    sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_info('widgets') ORDER BY cid")
        .fetch_all(store.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn in_memory_migrate_applies_both_fixtures() {
    let store = SqliteStore::in_memory().await.unwrap();
    store.migrate(&MIGRATOR).await.unwrap();
    assert_eq!(columns(&store).await, ["id", "name", "colour"]);
    // idempotent
    store.migrate(&MIGRATOR).await.unwrap();
}

#[tokio::test]
async fn migrate_to_stops_at_the_requested_version() {
    let store = SqliteStore::in_memory().await.unwrap();
    store.migrate_to(&MIGRATOR, 1).await.unwrap();
    assert_eq!(columns(&store).await, ["id", "name"]);
    store.migrate(&MIGRATOR).await.unwrap();
    assert_eq!(columns(&store).await, ["id", "name", "colour"]);
}

#[tokio::test]
async fn edited_applied_migration_is_drift() {
    let store = SqliteStore::in_memory().await.unwrap();
    store.migrate(&MIGRATOR).await.unwrap();
    let edited = Migrator::with_migrations(vec![
        Migration::new(
            1,
            "init".into(),
            MigrationType::Simple,
            AssertSqlSafe("CREATE TABLE widgets (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
                .into_sql_str(),
            false,
        ),
        MIGRATOR.iter().nth(1).unwrap().clone(),
    ]);
    let err = store.migrate(&edited).await.unwrap_err();
    assert!(
        matches!(err, StoreError::MigrationDrift { version: 1 }),
        "{err:?}"
    );
}

#[tokio::test]
async fn unique_violation_is_conflict() {
    let store = SqliteStore::in_memory().await.unwrap();
    store.migrate(&MIGRATOR).await.unwrap();
    for _ in 0..2 {
        let r = sqlx::query("INSERT INTO widgets (name) VALUES ('a')")
            .execute(store.pool())
            .await
            .classify();
        if let Err(e) = r {
            assert!(matches!(e, StoreError::Conflict { .. }), "{e:?}");
            assert_eq!(
                mbr_errors::ApiError::from(e).status(),
                http::StatusCode::CONFLICT
            );
            return;
        }
    }
    panic!("second insert should conflict");
}

#[tokio::test]
async fn file_store_uses_wal_and_foreign_keys() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::connect(dir.path().join("t.db")).await.unwrap();
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(mode, "wal");
    let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(fk, 1);
    assert!(format!("{store:?}").contains("t.db"));
}

#[tokio::test]
async fn health_is_up_and_named_sqlite() {
    let store = SqliteStore::in_memory().await.unwrap();
    assert_eq!(store.name(), "sqlite");
    assert_eq!(store.check().await, Status::Up);
    store.pool().close().await;
    assert_eq!(
        store.check().await,
        Status::Down("sqlite: unavailable".into())
    );
}
