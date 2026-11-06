//! T055: `SessionStoreAdapter` satisfies the tower-sessions `SessionStore` contract.
#![cfg(feature = "tower-sessions")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::time::Duration;

use mbr_auth_axum::tower_sessions::{DATA_CLAIM, PROVIDER, SessionStoreAdapter};
use mbr_auth_core::{MemoryAuthStore, SessionStore as _, TokenHash};
use serde_json::json;
use time::OffsetDateTime;
use tower_sessions::session::{Id, Record};
use tower_sessions::{ExpiredDeletion as _, SessionStore as _};

fn record(ttl: Duration) -> Record {
    let mut data = HashMap::new();
    data.insert("user".to_owned(), json!({"name": "alice", "n": 1}));
    Record {
        id: Id::default(),
        data,
        expiry_date: OffsetDateTime::now_utc() + ttl,
    }
}

#[tokio::test]
async fn create_load_save_delete_round_trip() {
    let mem = MemoryAuthStore::new();
    let store = SessionStoreAdapter::new(mem.clone());

    let mut rec = record(Duration::from_secs(600));
    store.create(&mut rec).await.expect("create");
    let loaded = store.load(&rec.id).await.expect("load").expect("present");
    assert_eq!(loaded.id, rec.id);
    assert_eq!(loaded.data, rec.data);
    assert_eq!(
        loaded.expiry_date.unix_timestamp(),
        rec.expiry_date.unix_timestamp()
    );

    // The row is an ordinary session: hashed id, tower-sessions provider, opaque data claim.
    let row = mem
        .find(&TokenHash::of_str(&rec.id.to_string()))
        .await
        .unwrap()
        .expect("row");
    assert_eq!(row.provider, PROVIDER);
    assert_eq!(row.user_id.as_str(), format!("{PROVIDER}#{}", rec.id));
    assert_eq!(row.identity.claims[DATA_CLAIM]["user"]["name"], "alice");

    rec.data.insert("counter".to_owned(), json!(2));
    store.save(&rec).await.expect("save");
    let loaded = store.load(&rec.id).await.unwrap().expect("still present");
    assert_eq!(loaded.data["counter"], 2);
    assert_eq!(mem.sessions_for_user(&row.user_id).await.unwrap().len(), 1);

    store.delete(&rec.id).await.expect("delete");
    assert!(store.load(&rec.id).await.unwrap().is_none());
    store.delete(&rec.id).await.expect("delete is idempotent");
}

#[tokio::test]
async fn expired_records_are_not_loaded_and_are_swept() {
    let mem = MemoryAuthStore::new();
    let store = SessionStoreAdapter::new(mem.clone());
    let mut rec = record(Duration::from_secs(600));
    store.create(&mut rec).await.unwrap();
    rec.expiry_date = OffsetDateTime::now_utc() - Duration::from_secs(1);
    store.save(&rec).await.unwrap();
    assert!(store.load(&rec.id).await.unwrap().is_none(), "expired");
    store.delete_expired().await.unwrap();
    assert!(
        mem.find(&TokenHash::of_str(&rec.id.to_string()))
            .await
            .unwrap()
            .is_none(),
        "swept"
    );
}

#[tokio::test]
async fn create_picks_a_fresh_id_on_collision() {
    let store = SessionStoreAdapter::new(MemoryAuthStore::new());
    let mut first = record(Duration::from_secs(60));
    store.create(&mut first).await.unwrap();
    let mut second = record(Duration::from_secs(60));
    second.id = first.id;
    store.create(&mut second).await.unwrap();
    assert_ne!(second.id, first.id);
    assert!(store.load(&first.id).await.unwrap().is_some());
    assert!(store.load(&second.id).await.unwrap().is_some());
}

#[tokio::test]
async fn unknown_id_loads_none() {
    let store = SessionStoreAdapter::new(MemoryAuthStore::new());
    assert!(store.load(&Id::default()).await.unwrap().is_none());
}
