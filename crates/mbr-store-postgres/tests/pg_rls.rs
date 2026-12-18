//! 021 US3: `begin_as` against a real Postgres with a forced row-level security policy.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_config::types::DatabaseConfig;
use mbr_store_postgres::rls::{CURRENT_USER_SETTING, set_current_user};
use mbr_store_postgres::{PgStore, StoreError};
use mbr_store_testkit::containers;
use secrecy::ExposeSecret as _;
use sqlx::Connection as _;

const SCHEMA: &str = "
CREATE TABLE user_credentials (user_id text NOT NULL, kind text NOT NULL, blob bytea NOT NULL);
ALTER TABLE user_credentials ENABLE ROW LEVEL SECURITY;
ALTER TABLE user_credentials FORCE ROW LEVEL SECURITY;
CREATE POLICY own_rows ON user_credentials
    USING (user_id = current_setting('app.current_user_id', true))
    WITH CHECK (user_id = current_setting('app.current_user_id', true));
GRANT SELECT, INSERT ON user_credentials TO app;
";

async fn count(tx: &mut sqlx::PgConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM user_credentials")
        .fetch_one(tx)
        .await
        .unwrap()
}

async fn insert(tx: &mut sqlx::PgConnection, user: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO user_credentials VALUES ($1, 'dndbeyond', '\\x00')")
        .bind(user)
        .execute(tx)
        .await
        .map(drop)
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn each_user_sees_only_their_own_rows() {
    let pg = containers::postgres().await.expect("postgres container");
    let mut owner = sqlx::PgConnection::connect(pg.owner_url.expose_secret())
        .await
        .unwrap();
    sqlx::raw_sql(SCHEMA).execute(&mut owner).await.unwrap();

    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 1; // one connection, so a leaked setting would show
    let store = PgStore::connect(cfg).await.unwrap();

    for user in ["user-a", "user-a", "user-b"] {
        let mut tx = store.begin_as(user).await.unwrap();
        insert(&mut tx, user).await.unwrap();
        tx.commit().await.unwrap();
    }

    let mut tx = store.begin_as("user-a").await.unwrap();
    assert_eq!(count(&mut tx).await, 2);
    let users: Vec<String> = sqlx::query_scalar("SELECT DISTINCT user_id FROM user_credentials")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(users, ["user-a"]);
    let refused = insert(&mut tx, "user-b").await.unwrap_err();
    assert!(
        refused.to_string().contains("row-level security"),
        "{refused}"
    );
    tx.rollback().await.unwrap();

    // Same pooled connection, no user: the setting ended with the transaction.
    let mut tx = store.begin().await.unwrap();
    let setting: Option<String> = sqlx::query_scalar("SELECT current_setting($1, true)")
        .bind(CURRENT_USER_SETTING)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(setting.as_deref().unwrap_or_default(), "");
    assert_eq!(count(&mut tx).await, 0);
    // A quoted id is a value, not SQL.
    set_current_user(&mut tx, "user-a' OR '1'='1")
        .await
        .unwrap();
    assert_eq!(count(&mut tx).await, 0);
    tx.rollback().await.unwrap();

    let mut tx = store.begin_as("user-b").await.unwrap();
    assert_eq!(count(&mut tx).await, 1);
    tx.rollback().await.unwrap();

    assert!(matches!(
        store.begin_as("").await,
        Err(StoreError::Config(_))
    ));
}
