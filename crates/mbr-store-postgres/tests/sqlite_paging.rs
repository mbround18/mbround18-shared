//! T034: `paging::fetch_page` over SQLite proves the generic SQL path offline: 250 rows page as
//! 100/100/50 with a `(created_at, id)` keyset, filters survive, and a tampered cursor is
//! rejected before any query.
#![cfg(feature = "sqlite")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_postgres::paging::fetch_page;
use mbr_store_postgres::{Cursor, Limit, SqliteStore, StoreError};

#[derive(Debug, sqlx::FromRow)]
struct Item {
    id: i64,
    created_at: i64,
    name: String,
}

const fn keyset(i: &Item) -> (i64, i64) {
    (i.created_at, i.id)
}

async fn seeded() -> SqliteStore {
    let store = SqliteStore::in_memory().await.unwrap();
    sqlx::query("CREATE TABLE items (id INTEGER PRIMARY KEY, created_at INTEGER NOT NULL, name TEXT NOT NULL)")
        .execute(store.pool())
        .await
        .unwrap();
    for i in 0..250i64 {
        // Five rows share each `created_at`, so the id tie-break matters.
        sqlx::query("INSERT INTO items (id, created_at, name) VALUES (?, ?, ?)")
            .bind(i + 1)
            .bind(i / 5)
            .bind(format!("item-{i}"))
            .execute(store.pool())
            .await
            .unwrap();
    }
    store
}

const SQL: &str = "SELECT id, created_at, name FROM items";
const ORDER: &[&str] = &["created_at", "id"];

#[tokio::test]
async fn pages_250_rows_as_100_100_50_in_keyset_order() {
    let store = seeded().await;
    let limit = Limit::clamp(Some(100), 50, 1000);
    let mut cursor: Option<Cursor> = None;
    let mut seen = Vec::new();
    let mut sizes = Vec::new();
    loop {
        let page = fetch_page(store.pool(), SQL, ORDER, cursor.as_ref(), limit, keyset)
            .await
            .unwrap();
        sizes.push(page.items.len());
        for w in page.items.windows(2) {
            assert!(keyset(&w[0]) < keyset(&w[1]), "order broken: {w:?}");
        }
        seen.extend(page.items.iter().map(|i| i.id));
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(sizes, [100, 100, 50]);
    let mut expect: Vec<i64> = (1..=250).collect();
    expect.sort_unstable();
    seen.sort_unstable();
    assert_eq!(seen, expect, "every row exactly once");
}

#[tokio::test]
async fn base_sql_filters_are_kept() {
    let store = seeded().await;
    let page = fetch_page(
        store.pool(),
        "SELECT id, created_at, name FROM items WHERE created_at >= 40",
        ORDER,
        None,
        Limit::clamp(Some(1000), 50, 1000),
        keyset,
    )
    .await
    .unwrap();
    assert_eq!(page.items.len(), 50);
    assert!(page.items.iter().all(|i| i.created_at >= 40));
    assert!(page.next_cursor.is_none());
    assert_eq!(page.items[0].name, "item-200");
}

#[tokio::test]
async fn tampered_cursor_is_rejected_before_querying() {
    // No table exists on this store: a query would fail with a database error, not InvalidCursor.
    let store = SqliteStore::in_memory().await.unwrap();
    let bad = Cursor::from_raw("not-a-cursor");
    let err = fetch_page::<_, _, Item, (i64, i64)>(
        store.pool(),
        SQL,
        ORDER,
        Some(&bad),
        Limit::clamp(None, 50, 1000),
        keyset,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor), "{err:?}");
    // A cursor for a different keyset shape is also invalid.
    let other = Cursor::encode(&(String::from("text"),));
    let err = fetch_page::<_, _, Item, (i64, i64)>(
        store.pool(),
        SQL,
        ORDER,
        Some(&other),
        Limit::clamp(None, 50, 1000),
        keyset,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor), "{err:?}");
}

#[tokio::test]
async fn bad_order_columns_are_config_errors() {
    let store = SqliteStore::in_memory().await.unwrap();
    let lim = Limit::clamp(None, 50, 1000);
    let err =
        fetch_page::<_, _, Item, (i64, i64)>(store.pool(), SQL, &["created_at"], None, lim, keyset)
            .await
            .unwrap_err();
    assert!(matches!(err, StoreError::Config(_)), "arity: {err:?}");
    let err = fetch_page::<_, _, Item, (i64, i64)>(
        store.pool(),
        SQL,
        &["created_at; DROP TABLE items", "id"],
        None,
        lim,
        keyset,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StoreError::Config(_)), "injection: {err:?}");
}
