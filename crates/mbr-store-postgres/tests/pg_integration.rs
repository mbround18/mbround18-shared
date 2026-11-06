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

// ---- T032: advisory locks and keyset paging -------------------------------------------------

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn advisory_lock_serialises_two_transactions() {
    use std::time::Instant;

    use mbr_store_postgres::lock::{advisory_xact_lock, key_for};
    use tokio::sync::Barrier;

    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    let key = key_for("test", "serialise");
    let barrier = Arc::new(Barrier::new(2));

    let holder = {
        let store = store.clone();
        let barrier = Arc::clone(&barrier);
        tokio::spawn(async move {
            let mut tx = store.begin().await.unwrap();
            advisory_xact_lock(&mut tx, key).await.unwrap();
            barrier.wait().await; // the lock is held before the waiter starts
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let released = Instant::now();
            tx.commit().await.unwrap();
            released
        })
    };
    let waiter = {
        let store = store.clone();
        let barrier = Arc::clone(&barrier);
        tokio::spawn(async move {
            barrier.wait().await;
            let mut tx = store.begin().await.unwrap();
            advisory_xact_lock(&mut tx, key).await.unwrap();
            let acquired = Instant::now();
            tx.rollback().await.unwrap();
            acquired
        })
    };
    let (released, acquired) = (holder.await.unwrap(), waiter.await.unwrap());
    assert!(
        acquired >= released,
        "waiter acquired the key before the holder released it"
    );

    // Different keys do not block each other.
    let mut a = store.begin().await.unwrap();
    advisory_xact_lock(&mut a, key_for("test", "a"))
        .await
        .unwrap();
    let mut b = store.begin().await.unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        advisory_xact_lock(&mut b, key_for("test", "b")),
    )
    .await
    .expect("independent key must not block")
    .unwrap();
    a.rollback().await.unwrap();
    b.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn advisory_lock_released_on_rollback() {
    use mbr_store_postgres::lock::{advisory_xact_lock, key_for};

    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    let key = key_for("test", "rollback");
    let mut tx = store.begin().await.unwrap();
    advisory_xact_lock(&mut tx, key).await.unwrap();
    tx.rollback().await.unwrap();

    let mut again = store.begin().await.unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        advisory_xact_lock(&mut again, key),
    )
    .await
    .expect("rollback must release the lock")
    .unwrap();
    again.rollback().await.unwrap();
}

#[derive(Debug, sqlx::FromRow)]
struct Event {
    id: i64,
    created_at: chrono::DateTime<chrono::Utc>,
}

const fn event_keyset(e: &Event) -> (chrono::DateTime<chrono::Utc>, i64) {
    (e.created_at, e.id)
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn fetch_page_stable_under_insert() {
    use mbr_store_postgres::paging::fetch_page;
    use mbr_store_postgres::{Cursor, Limit};

    const SQL: &str = "SELECT id, created_at FROM events";
    const ORDER: &[&str] = &["created_at", "id"];

    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    let harness = SchemaHarness::new(&store).await.unwrap();
    let pool = harness.pool();
    sqlx::raw_sql(
        "CREATE TABLE events (id BIGSERIAL PRIMARY KEY, created_at TIMESTAMPTZ NOT NULL); \
         INSERT INTO events (created_at) \
         SELECT TIMESTAMPTZ '2026-01-01T00:00:00Z' + make_interval(secs => g / 5) \
         FROM generate_series(1, 250) AS g;",
    )
    .execute(pool)
    .await
    .unwrap();

    let limit = Limit::clamp(Some(100), 50, 1000);

    let first = fetch_page(pool, SQL, ORDER, None, limit, event_keyset)
        .await
        .unwrap();
    assert_eq!(first.items.len(), 100);
    let cursor = first.next_cursor.clone().expect("more pages");

    // Rows land both behind the cursor (ignored) and ahead of it (picked up) between pages.
    sqlx::raw_sql(
        "INSERT INTO events (created_at) VALUES (TIMESTAMPTZ '2025-12-31T00:00:00Z'); \
         INSERT INTO events (created_at) \
         SELECT TIMESTAMPTZ '2026-02-01T00:00:00Z' + make_interval(secs => g) \
         FROM generate_series(1, 5) AS g;",
    )
    .execute(pool)
    .await
    .unwrap();

    let mut seen: Vec<i64> = first.items.iter().map(|e| e.id).collect();
    let mut next: Option<Cursor> = Some(cursor);
    let mut sizes = vec![100];
    while let Some(c) = next {
        let page = fetch_page(pool, SQL, ORDER, Some(&c), limit, event_keyset)
            .await
            .unwrap();
        sizes.push(page.items.len());
        seen.extend(page.items.iter().map(|e| e.id));
        next = page.next_cursor;
    }
    assert_eq!(sizes, [100, 100, 55]);
    let distinct: std::collections::BTreeSet<i64> = seen.iter().copied().collect();
    assert_eq!(distinct.len(), seen.len(), "a row appeared twice");
    assert!(
        (1..=250).all(|id| distinct.contains(&id)),
        "original rows lost"
    );
    assert!(
        !distinct.contains(&251),
        "row inserted behind the cursor must not appear"
    );
    harness.teardown().await.unwrap();
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn fetch_page_rejects_tampered_cursor() {
    use mbr_store_postgres::paging::fetch_page;
    use mbr_store_postgres::{Cursor, Limit};

    let (_pg, cfg) = cfg().await;
    let store = PgStore::connect(cfg).await.unwrap();
    // No `events` table on this connection: a query would be a database error, not InvalidCursor.
    let bad = Cursor::from_raw("AQ.tampered");
    let err = fetch_page::<_, _, Event, (chrono::DateTime<chrono::Utc>, i64)>(
        store.pool(),
        "SELECT id, created_at FROM events",
        &["created_at", "id"],
        Some(&bad),
        Limit::clamp(None, 50, 1000),
        event_keyset,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor), "{err:?}");
}
