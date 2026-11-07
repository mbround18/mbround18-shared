//! T024: `idempotent_insert` against a real Postgres (`make integration`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::sync::{Arc, LazyLock};

use mbr_config::types::DatabaseConfig;
use mbr_idempotency::{Created, idempotent_insert};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;

static INSERT_LEAD: LazyLock<String> = LazyLock::new(|| {
    idempotent_insert(
        "leads",
        &["team", "event", "raw"],
        &["team", "event", "raw"],
    )
    .expect("valid identifiers")
});

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Lead {
    id: i64,
    team: String,
    event: String,
    raw: Option<String>,
}

#[tokio::test]
#[ignore = "needs Docker; run via `make integration`"]
async fn idempotent_insert_reports_again_and_documents_the_null_caveat() {
    let pg: Arc<containers::Postgres> = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    let pool = harness.pool();
    sqlx::query(
        "CREATE TABLE leads (id bigserial PRIMARY KEY, team text NOT NULL, event text NOT NULL, \
         raw text, UNIQUE (team, event, raw))",
    )
    .execute(pool)
    .await
    .unwrap();

    let insert = |raw: Option<&'static str>| {
        sqlx::query_as::<_, Created<Lead>>(INSERT_LEAD.as_str())
            .bind("t")
            .bind("e")
            .bind(raw)
            .fetch_one(pool)
    };

    let first = insert(Some("scan-1")).await.unwrap();
    assert!(!first.again);
    let second = insert(Some("scan-1")).await.unwrap();
    assert!(second.again);
    assert_eq!(second.value, first.value, "the existing row comes back");

    let other = insert(Some("scan-2")).await.unwrap();
    assert!(!other.again);
    assert_ne!(other.value.id, first.value.id);

    // Caveat (research R8): NULLs in a conflict column never conflict, so these are NOT
    // deduplicated. Use NOT NULL columns or a NULLS NOT DISTINCT index (Postgres 15+).
    let n1 = insert(None).await.unwrap();
    let n2 = insert(None).await.unwrap();
    assert!(!n1.again);
    assert!(!n2.again, "NULL conflict columns are not deduplicated");
    assert_ne!(n1.value.id, n2.value.id);
}
