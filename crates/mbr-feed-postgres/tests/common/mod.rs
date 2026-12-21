//! A database of its own for each test, in the shared Postgres container, so tests that kill
//! connections or count them can't disturb each other.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use mbr_feed_core::{RowStamp, Stamped};
use mbr_store_testkit::containers::{self, Postgres};
use secrecy::ExposeSecret as _;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, PgPool};

pub struct Db {
    pub pool: PgPool,
    pub name: String,
    _pg: Arc<Postgres>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Event {
    pub id: i64,
    pub topic: i64,
    pub created_at: DateTime<Utc>,
}

impl Stamped for Event {
    fn stamp(&self) -> RowStamp {
        RowStamp {
            id: self.id,
            at: SystemTime::from(self.created_at),
        }
    }
}

/// A fresh database `name` with an `events` table whose stamp defaults to `clock_timestamp()`.
pub async fn fresh_db(name: &str) -> Db {
    let pg = containers::postgres().await.expect("docker");
    let url = pg.owner_url.expose_secret().to_owned();
    let admin = PgPool::connect(&url).await.unwrap();
    sqlx::query(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
    )))
    .execute(&admin)
    .await
    .unwrap();
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    let base = url.rsplit_once('/').unwrap().0;
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&format!("{base}/{name}"))
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE events (
            id bigserial PRIMARY KEY,
            topic bigint NOT NULL,
            created_at timestamptz NOT NULL DEFAULT clock_timestamp()
        )",
    )
    .execute(&pool)
    .await
    .unwrap();
    Db {
        pool,
        name: name.to_owned(),
        _pg: pg,
    }
}

impl Db {
    /// Insert one row per topic in one statement; returns the ids.
    pub async fn insert(&self, topics: &[i64]) -> Vec<i64> {
        sqlx::query_scalar("INSERT INTO events (topic) SELECT unnest($1::bigint[]) RETURNING id")
            .bind(topics)
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// Backends of the hub's listener in this database.
    pub async fn listener_pids(&self) -> Vec<i32> {
        sqlx::query_scalar(
            "SELECT pid FROM pg_stat_activity WHERE datname = $1 AND application_name = $2",
        )
        .bind(&self.name)
        .bind(mbr_feed_postgres::LISTENER_APPLICATION_NAME)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    /// Kill the hub's listener connection.
    pub async fn kill_listener(&self) {
        let pids = self.listener_pids().await;
        assert_eq!(pids.len(), 1, "one listener per hub");
        sqlx::query("SELECT pg_terminate_backend($1)")
            .bind(pids[0])
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

/// Wait up to `limit` for `check` to hold.
pub async fn eventually(limit: Duration, mut check: impl FnMut() -> bool) -> bool {
    let start = tokio::time::Instant::now();
    while start.elapsed() < limit {
        if check() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    check()
}
