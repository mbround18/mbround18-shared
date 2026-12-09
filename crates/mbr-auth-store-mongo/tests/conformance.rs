//! The session-store conformance suite against a Dockerised MongoDB 7, one database per test.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use mbr_auth_store_mongo::{MongoAuthStore, indexes};
use mbr_auth_testkit::session_store_conformance;
use mbr_store_mongo::bson::doc;
use mbr_store_mongo::{MongoConfig, MongoStores};
use mbr_store_testkit::containers::{self, Mongo};
use tokio::sync::OnceCell;

// Held for the whole process so tests running one after another share one container. A `static`
// is never dropped: the container carries the repo's test label and `scripts/clean-house.sh` (run
// by the Makefile test targets) removes it, as with the Postgres store's container.
static MONGO: OnceCell<Arc<Mongo>> = OnceCell::const_new();
static DATABASES: AtomicU32 = AtomicU32::new(0);

async fn server() -> &'static Arc<Mongo> {
    MONGO
        .get_or_init(|| async {
            let mongo = containers::mongo().await.expect("mongo container");
            // The suite drives a fake clock set in 2023, so every stored expiry is already in the
            // past for the TTL monitor. Switch it off so it cannot race the assertions.
            let admin = MongoStores::connect(MongoConfig::new(uri(&mongo, "admin")))
                .await
                .expect("connect admin");
            admin
                .client()
                .database("admin")
                .run_command(doc! { "setParameter": 1, "ttlMonitorEnabled": false })
                .await
                .expect("disable the TTL monitor");
            mongo
        })
        .await
}

fn uri(mongo: &Mongo, db: &str) -> String {
    format!("mongodb://{}:{}/{db}", mongo.host, mongo.port)
}

async fn fresh_store() -> Result<MongoAuthStore, mbr_auth_store_mongo::MongoStoreError> {
    let mongo = server().await;
    let n = DATABASES.fetch_add(1, Ordering::Relaxed);
    let stores =
        MongoStores::connect(MongoConfig::new(uri(mongo, &format!("auth_test_{n}")))).await?;
    MongoAuthStore::new(&stores).await
}

session_store_conformance!(sessions, fresh_store());

#[tokio::test]
async fn new_is_idempotent_and_creates_the_named_indexes() {
    let store = fresh_store().await.unwrap();
    MongoAuthStore::new(store.stores()).await.unwrap();
    for spec in indexes() {
        let names = store
            .stores()
            .database()
            .collection::<mbr_store_mongo::bson::Document>(&spec.collection)
            .list_index_names()
            .await
            .unwrap();
        assert!(
            names.contains(&spec.name),
            "{} missing on {}",
            spec.name,
            spec.collection
        );
    }
}

#[tokio::test]
async fn concurrent_takes_have_one_winner() {
    use mbr_auth_core::challenge::{ChallengeKind, ChallengeStore as _};
    use mbr_auth_testkit::conformance::session_store::challenge;

    let store = fresh_store().await.unwrap();
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let c = challenge("race", ChallengeKind::OidcLogin, now);
    store.insert(&c).await.unwrap();
    let takes = (0..16).map(|_| store.take("race", ChallengeKind::OidcLogin, now));
    let won = futures::future::join_all(takes)
        .await
        .into_iter()
        .filter(|r| matches!(r, Ok(Some(_))))
        .count();
    assert_eq!(won, 1);
}

#[tokio::test]
async fn concurrent_epoch_bumps_are_not_lost() {
    use mbr_auth_core::session::SessionStore as _;
    use mbr_auth_testkit::conformance::session_store::identity;

    let store = fresh_store().await.unwrap();
    let user = identity("alice").user_id();
    let bumps = (0..16).map(|_| store.bump_authz_epoch(&user));
    let mut seen: Vec<u64> = futures::future::join_all(bumps)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    seen.sort_unstable();
    assert_eq!(seen, (1..=16).collect::<Vec<_>>());
    assert_eq!(store.authz_epoch(&user).await.unwrap(), 16);
}
