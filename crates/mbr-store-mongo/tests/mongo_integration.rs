//! T069: `MongoStores` and `MongoKv` against a MongoDB 7 container; `make test-integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures::TryStreamExt as _;
use mbr_health::{HealthCheck, Status};
use mbr_store_mongo::bson::{Document, doc};
use mbr_store_mongo::{
    Cursor, IndexSpec, KV_TTL_INDEX, KvEntry, KvStore, Limit, MongoConfig, MongoKv, MongoStores,
    Page, Result, StoreError,
};
use mbr_store_testkit::containers::{self, Mongo};
use mbr_testkit::FakeClock;
use secrecy::ExposeSecret as _;
use serde_json::Value;
use testcontainers::runners::AsyncRunner as _;
use testcontainers::{ContainerAsync, ImageExt as _};
use testcontainers_modules::mongo::Mongo as MongoImage;

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Keeps the shared container alive for as long as the store is used (a `static` holder would
/// leak it past process exit).
struct HeldKv {
    kv: MongoKv<Value, FakeClock>,
    _mongo: Arc<Mongo>,
}

impl KvStore for HeldKv {
    type Value = Value;

    async fn get(&self, key: &str) -> Result<Option<KvEntry<Value>>> {
        self.kv.get(key).await
    }

    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()> {
        self.kv.put(key, value, ttl).await
    }

    async fn delete(&self, key: &str) -> Result<bool> {
        self.kv.delete(key).await
    }

    async fn list_prefix(
        &self,
        prefix: &str,
        limit: Limit,
        cursor: Option<Cursor>,
    ) -> Result<Page<KvEntry<Value>>> {
        self.kv.list_prefix(prefix, limit, cursor).await
    }
}

fn unique(prefix: &str) -> String {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("{prefix}_{n}_{nanos:x}")
}

async fn shared() -> (Arc<Mongo>, MongoStores) {
    let mongo = containers::mongo().await.expect("mongo container");
    let stores = MongoStores::connect(MongoConfig::new(mongo.uri.expose_secret().to_owned()))
        .await
        .expect("connect");
    (mongo, stores)
}

mbr_store_testkit::kv_conformance!(
    || async {
        let (mongo, stores) = shared().await;
        let clock = FakeClock::epoch();
        let coll = stores.collection::<Document>(&unique("kv"));
        let kv = MongoKv::<Value, _>::with_clock(&coll, clock.clone());
        kv.ensure_indexes().await.expect("ttl index");
        (HeldKv { kv, _mongo: mongo }, clock)
    },
    ignore
);

#[tokio::test]
#[ignore = "needs Docker"]
async fn connect_times_out_in_5s_on_closed_port() {
    // Bound but never accepted: the TCP handshake completes and the hello hangs.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let cfg = MongoConfig::new(format!("mongodb://127.0.0.1:{port}/x"))
        .server_selection_timeout(Duration::from_secs(1));
    let started = Instant::now();
    let err = MongoStores::connect(cfg).await.expect_err("nobody answers");
    let elapsed = started.elapsed();
    assert!(matches!(err, StoreError::Unavailable(_)), "{err:?}");
    assert!(err.is_retryable());
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
    drop(listener);

    // A closed port fails fast with the same classification.
    let cfg = MongoConfig::new(format!("mongodb://127.0.0.1:{port}/x"))
        .server_selection_timeout(Duration::from_secs(1));
    let err = MongoStores::connect(cfg).await.expect_err("refused");
    assert!(matches!(err, StoreError::Unavailable(_)), "{err:?}");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn connect_pings_and_redacts() {
    let (mongo, stores) = shared().await;
    let dbg = format!("{stores:?}");
    assert!(
        dbg.contains(&mongo.database) && !dbg.contains("mongodb://"),
        "{dbg}"
    );
    assert_eq!(stores.database().name(), mongo.database);
    assert!(matches!(stores.check().await, Status::Up));
    assert_eq!(stores.name(), "mongodb");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn ensure_indexes_idempotent_with_ttl() {
    let (_mongo, stores) = shared().await;
    let coll = unique("idx");
    let specs = [
        IndexSpec::new(&coll, "email_1", doc! { "email": 1 }).unique(),
        IndexSpec::new(&coll, "expires_at_ttl", doc! { "expires_at": 1 })
            .expire_after(Duration::ZERO),
        IndexSpec::new(&coll, "active_kind_1", doc! { "kind": 1 })
            .partial_filter(doc! { "active": true }),
    ];
    stores.ensure_indexes(&specs).await.unwrap();
    stores.ensure_indexes(&specs).await.unwrap();
    let indexes: Vec<_> = stores
        .collection::<Document>(&coll)
        .list_indexes()
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert_eq!(indexes.len(), 4, "_id_ plus three: {indexes:?}");
    let ttl = indexes
        .iter()
        .find(|m| m.options.as_ref().and_then(|o| o.name.as_deref()) == Some("expires_at_ttl"))
        .expect("ttl index");
    assert_eq!(
        ttl.options.as_ref().unwrap().expire_after,
        Some(Duration::ZERO)
    );
    let uniq = indexes
        .iter()
        .find(|m| m.options.as_ref().and_then(|o| o.name.as_deref()) == Some("email_1"))
        .expect("unique index");
    assert_eq!(uniq.options.as_ref().unwrap().unique, Some(true));
    let partial = indexes
        .iter()
        .find(|m| m.options.as_ref().and_then(|o| o.name.as_deref()) == Some("active_kind_1"))
        .expect("partial index");
    assert_eq!(
        partial.options.as_ref().unwrap().partial_filter_expression,
        Some(doc! { "active": true })
    );

    // Same name, different definition: a configuration error, not a crash.
    let conflicting = [IndexSpec::new(&coll, "email_1", doc! { "email": -1 })];
    let err = stores.ensure_indexes(&conflicting).await.unwrap_err();
    assert!(matches!(err, StoreError::Config(_)), "{err:?}");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn duplicate_key_is_conflict() {
    let (_mongo, stores) = shared().await;
    let coll = stores.collection::<Document>(&unique("dup"));
    coll.insert_one(doc! { "_id": "a", "n": 1 }).await.unwrap();
    let err = coll
        .insert_one(doc! { "_id": "a", "n": 2 })
        .await
        .unwrap_err();
    let e = mbr_store_mongo::classify(err);
    assert!(
        matches!(&e, StoreError::Conflict { constraint: Some(c) } if c == "_id_"),
        "{e:?}"
    );
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn kv_expired_entries_are_hidden_and_ttl_index_present() {
    let (_mongo, stores) = shared().await;
    let clock = FakeClock::epoch();
    let name = unique("kvttl");
    let coll = stores.collection::<Document>(&name);
    let kv = MongoKv::<Value, _>::with_clock(&coll, clock.clone());
    kv.ensure_indexes().await.unwrap();
    let names = coll.list_index_names().await.unwrap();
    assert!(names.iter().any(|n| n == KV_TTL_INDEX), "{names:?}");
    kv.put("k", Value::from(1), Some(Duration::from_secs(10)))
        .await
        .unwrap();
    assert!(kv.get("k").await.unwrap().is_some());
    clock.advance(Duration::from_secs(11));
    assert!(kv.get("k").await.unwrap().is_none());
    // The document is still on disk until the TTL monitor runs; delete reports it as gone.
    assert!(!kv.delete("k").await.unwrap());
    assert!(kv.get("k").await.unwrap().is_none());
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn health_down_after_stop() {
    let container: ContainerAsync<MongoImage> = MongoImage::default()
        .with_tag("7")
        .with_label("org.mbround18.shared", "test")
        .start()
        .await
        .expect("start mongo");
    let port = container.get_host_port_ipv4(27017).await.unwrap();
    let cfg = MongoConfig::new(format!("mongodb://127.0.0.1:{port}/mbr_test"))
        .server_selection_timeout(Duration::from_secs(5));
    let stores = MongoStores::connect(cfg).await.expect("connect");
    assert!(matches!(stores.check().await, Status::Up));
    container.stop().await.unwrap();
    let started = Instant::now();
    let status = stores.check().await;
    assert!(matches!(status, Status::Down(_)), "{status:?}");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "probe must honour READY_TIMEOUT"
    );
    drop(container);
}
