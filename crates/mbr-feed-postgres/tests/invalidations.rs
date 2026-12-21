//! US4: `mbr-cache-local` forgets across replicas over Postgres (036 T017).
#![cfg(all(feature = "integration", feature = "invalidations"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Db, eventually, fresh_db};
use mbr_cache_local::testkit::invalidations_conformance;
use mbr_cache_local::{AttachHandle, Filled, LocalCache, Salt, attach};
use mbr_feed_postgres::{PgInvalidations, PgListenerHub};

type Cache = Arc<LocalCache<str, u32>>;

/// A replica: its own hub (its own listener connection) on the shared database.
struct Replica {
    hub: PgListenerHub,
    pid: i32,
}

async fn replica(db: &Db) -> Replica {
    let before = db.listener_pids().await;
    let hub = PgListenerHub::start(&db.pool).await.unwrap();
    let pid = db
        .listener_pids()
        .await
        .into_iter()
        .find(|p| !before.contains(p))
        .expect("the new hub's listener");
    Replica { hub, pid }
}

async fn cache(db: &Db, hub: &PgListenerHub, name: &str) -> (Cache, AttachHandle) {
    let cache = LocalCache::builder(name)
        .ttl(Duration::from_secs(60))
        .max_entries(1_000)
        .salt(Salt::from_bytes([4; 32]))
        .build()
        .unwrap();
    let handle = attach(&cache, PgInvalidations::new(db.pool.clone(), hub))
        .await
        .unwrap();
    (cache, handle)
}

fn put(cache: &Cache, key: &str, v: u32) {
    let t = cache.ticket(key);
    assert_eq!(cache.fill(t, v), Filled::Stored);
}

async fn kill(db: &Db, pid: i32) {
    sqlx::query("SELECT pg_terminate_backend($1)")
        .bind(pid)
        .execute(&db.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn the_transport_conforms() {
    let db = fresh_db("cache_conformance").await;
    let a = replica(&db).await;
    let b = replica(&db).await;
    let ta = PgInvalidations::new(db.pool.clone(), &a.hub);
    let tb = PgInvalidations::new(db.pool.clone(), &b.hub);
    invalidations_conformance(&ta, &tb, || kill(&db, a.pid)).await;
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn a_forget_reaches_the_other_replica_within_100_ms() {
    let db = fresh_db("cache_forget_latency").await;
    let (a, b) = (replica(&db).await, replica(&db).await);
    let (ca, _ha) = cache(&db, &a.hub, "grants").await;
    let (cb, _hb) = cache(&db, &b.hub, "grants").await;

    let mut latencies = Vec::new();
    for i in 0..20 {
        let key = format!("token-{i}");
        put(&cb, &key, i);
        let start = Instant::now();
        ca.forget(&key).await.unwrap();
        assert!(eventually(Duration::from_secs(2), || cb.get(&key).is_none()).await);
        latencies.push(start.elapsed());
    }
    latencies.sort();
    let p95 = latencies[latencies.len() * 95 / 100 - 1];
    assert!(p95 <= Duration::from_millis(100), "p95 {p95:?}");
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn a_killed_listener_clears_its_caches() {
    let db = fresh_db("cache_gap").await;
    let a = replica(&db).await;
    let (ca, _h) = cache(&db, &a.hub, "grants").await;
    put(&ca, "token", 1);
    let ticket = ca.ticket("other");
    kill(&db, a.pid).await;
    assert!(eventually(Duration::from_secs(10), || ca.is_empty()).await);
    assert_eq!(ca.fill(ticket, 2), Filled::Refused);
    assert!(ca.metrics().clears() >= 1);
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn with_the_pool_closed_forget_errors_and_still_forgets() {
    let db = fresh_db("cache_pool_closed").await;
    let a = replica(&db).await;
    let (ca, _h) = cache(&db, &a.hub, "grants").await;
    put(&ca, "token", 1);
    db.pool.close().await;
    let err = ca.forget("token").await.unwrap_err();
    assert!(err.to_string().contains("transport"), "{err}");
    assert_eq!(ca.get("token"), None);
}

#[tokio::test]
#[ignore = "needs Docker (make test-integration)"]
async fn caches_in_one_process_share_one_listener() {
    let db = fresh_db("cache_one_listener").await;
    let a = replica(&db).await;
    let (grants, _g) = cache(&db, &a.hub, "grants").await;
    let (sessions, _s) = cache(&db, &a.hub, "sessions").await;
    assert_eq!(db.listener_pids().await, vec![a.pid]);

    put(&grants, "k", 1);
    put(&sessions, "k", 2);
    grants.forget("k").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((grants.get("k"), sessions.get("k")), (None, Some(2)));
}
