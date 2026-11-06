//! T062/T065: `RedisCache` against a Redis 7 container; `make test-integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use std::future::Future;

use mbr_cache_redis::{Cache, CacheError, LockGuard, RedisCache, RedisConfig, Result};
use mbr_health::{HealthCheck, Status};
use mbr_store_testkit::containers::{self, Redis};
use mbr_testkit::FakeClock;
use mbr_testkit_http::capture_logs;
use secrecy::SecretString;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use testcontainers::runners::AsyncRunner as _;
use testcontainers::{ContainerAsync, ImageExt as _};
use testcontainers_modules::redis::{REDIS_PORT, Redis as RedisImage};
use tracing::Level;

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Keeps the shared container alive for as long as the cache is used, so the last test to
/// finish removes it (a `static` holder would leak it past process exit).
#[derive(Clone)]
struct HeldCache {
    cache: RedisCache,
    _redis: Arc<Redis>,
}

impl Cache for HeldCache {
    async fn get<T: DeserializeOwned + Send>(&self, area: &str, id: &str) -> Result<Option<T>> {
        self.cache.get(area, id).await
    }

    async fn set<T: Serialize + Sync>(
        &self,
        area: &str,
        id: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<()> {
        self.cache.set(area, id, value, ttl).await
    }

    async fn delete(&self, area: &str, id: &str) -> Result<bool> {
        self.cache.delete(area, id).await
    }

    async fn get_or_compute<T, F, Fut>(
        &self,
        area: &str,
        id: &str,
        ttl: Duration,
        f: F,
    ) -> Result<T>
    where
        T: Serialize + DeserializeOwned + Send + Sync,
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = Result<T>> + Send,
    {
        self.cache.get_or_compute(area, id, ttl, f).await
    }

    async fn try_lock(&self, id: &str, ttl: Duration) -> Result<Option<LockGuard>> {
        self.cache.try_lock(id, ttl).await
    }

    async fn queue_push<T: Serialize + Sync>(&self, queue: &str, item: &T) -> Result<()> {
        self.cache.queue_push(queue, item).await
    }

    async fn queue_pop<T: DeserializeOwned + Send>(
        &self,
        queue: &str,
        timeout: Duration,
    ) -> Result<Option<T>> {
        self.cache.queue_pop(queue, timeout).await
    }
}

async fn shared() -> HeldCache {
    let redis = containers::redis().await.expect("redis container");
    HeldCache {
        cache: connect(&redis.url).await,
        _redis: redis,
    }
}

/// A service name no other concurrently running test uses.
fn unique_service() -> String {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("t{n}-{nanos:x}")
}

async fn connect(url: &SecretString) -> RedisCache {
    RedisCache::builder(&unique_service())
        .connect(RedisConfig::new(url.clone()))
        .await
        .expect("connect")
}

mbr_store_testkit::cache_conformance!(|| async { (shared().await, FakeClock::epoch()) }, ignore);

/// A private container for tests that count connections or pause the server.
async fn own_container() -> (ContainerAsync<RedisImage>, SecretString) {
    let container = RedisImage::default()
        .with_tag("7-alpine")
        .with_label("org.mbround18.shared", "test")
        .start()
        .await
        .expect("start redis");
    let port = container
        .get_host_port_ipv4(REDIS_PORT)
        .await
        .expect("port");
    let url = SecretString::from(format!("redis://127.0.0.1:{port}"));
    (container, url)
}

async fn client_count(url: &SecretString) -> usize {
    use secrecy::ExposeSecret as _;
    let client = redis::Client::open(url.expose_secret()).unwrap();
    let mut conn = client.get_multiplexed_async_connection().await.unwrap();
    let list: String = redis::cmd("CLIENT")
        .arg("LIST")
        .query_async(&mut conn)
        .await
        .unwrap();
    // Minus the connection asking.
    list.lines().filter(|l| !l.trim().is_empty()).count() - 1
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn one_connection_manager_per_process() {
    let (_container, url) = own_container().await;
    let before = client_count(&url).await;
    let cache = connect(&url).await;
    let clones: Vec<RedisCache> = (0..5).map(|_| cache.clone()).collect();
    for (i, c) in clones.iter().enumerate() {
        c.set("c", &i.to_string(), &json!(i), Duration::from_secs(30))
            .await
            .unwrap();
    }
    assert_eq!(
        client_count(&url).await,
        before + 1,
        "one cache plus five clones must hold exactly one connection"
    );
    let second = connect(&url).await;
    assert_eq!(client_count(&url).await, before + 2);
    drop((cache, clones, second));
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn degraded_health_and_get_none_when_down() {
    let (container, url) = own_container().await;
    let cache = RedisCache::builder(&unique_service())
        .degrade_on_error(true)
        .response_timeout(Duration::from_millis(300))
        .connect(RedisConfig::new(url.clone()))
        .await
        .unwrap();
    let strict = RedisCache::builder(&unique_service())
        .response_timeout(Duration::from_millis(300))
        .connect(RedisConfig::new(url))
        .await
        .unwrap();
    // Each cache has its own service namespace, so seed both.
    for c in [&cache, &strict] {
        c.set("a", "k", &json!("v"), Duration::from_secs(60))
            .await
            .unwrap();
    }
    assert_eq!(cache.check().await, Status::Up);

    container.pause().await.expect("pause");
    let logs = capture_logs();
    assert_eq!(
        cache.check().await,
        Status::degraded("redis: unreachable"),
        "health must degrade"
    );
    assert_eq!(cache.get::<Value>("a", "k").await.unwrap(), None);
    cache
        .set("a", "k2", &json!(1), Duration::from_secs(60))
        .await
        .unwrap();
    // Not "k": a command written to the paused socket is executed once the server resumes.
    assert!(!cache.delete("a", "absent").await.unwrap());
    assert!(logs.count(Level::WARN) >= 3, "{:?}", logs.events());
    assert!(logs.find(Level::WARN, "cache degraded").is_some());
    let lock = cache.try_lock("job", Duration::from_secs(5)).await;
    assert!(
        matches!(lock, Err(CacheError::Unavailable(_))),
        "locks never degrade: {lock:?}"
    );
    let strict_get = strict.get::<Value>("a", "k").await;
    assert!(
        matches!(strict_get, Err(CacheError::Unavailable(_))),
        "{strict_get:?}"
    );
    drop(lock);

    container.unpause().await.expect("unpause");
    // The degrading cache answers `Ok(None)` while the manager reconnects, so wait on the
    // strict one until the server is reachable again.
    let mut recovered = None;
    for _ in 0..40 {
        if let Ok(v) = strict.get::<Value>("a", "k").await {
            recovered = v;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(recovered, Some(json!("v")), "value survives a pause");
    assert_eq!(
        cache.get::<Value>("a", "k").await.unwrap(),
        Some(json!("v")),
        "degrading cache reconnects too"
    );
    assert_eq!(cache.check().await, Status::Up);
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn rediss_required_for_non_loopback() {
    let cfg = RedisConfig::new(SecretString::from("redis://cache.internal:6379"));
    let err = RedisCache::connect("svc", cfg)
        .await
        .expect_err("plaintext");
    match err {
        CacheError::Config(msg) => {
            assert!(msg.contains("cache.internal"), "{msg}");
            assert!(msg.contains("rediss://"), "{msg}");
            assert!(!msg.contains("6379"), "URL leaked: {msg}");
        }
        other => panic!("expected Config, got {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn stale_lock_guard_cannot_delete_newer_lock() {
    let cache = shared().await;
    let stale = cache
        .try_lock("rotate", Duration::from_secs(1))
        .await
        .unwrap()
        .expect("first lock");
    tokio::time::sleep(Duration::from_millis(1600)).await;
    let fresh = cache
        .try_lock("rotate", Duration::from_secs(30))
        .await
        .unwrap()
        .expect("expired lock can be retaken");
    assert!(
        !stale.release().await.unwrap(),
        "stale token must not delete"
    );
    assert!(
        cache
            .try_lock("rotate", Duration::from_secs(30))
            .await
            .unwrap()
            .is_none(),
        "fresh lock still held"
    );
    assert!(fresh.release().await.unwrap());
    assert!(
        cache
            .try_lock("rotate", Duration::from_secs(30))
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn blocking_pop_wakes_on_push_and_times_out() {
    let cache = shared().await;
    let started = std::time::Instant::now();
    assert_eq!(
        cache
            .queue_pop::<Value>("mail", Duration::from_secs(1))
            .await
            .unwrap(),
        None
    );
    assert!(started.elapsed() >= Duration::from_millis(900));
    let pusher = cache.clone();
    let push = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        pusher.queue_push("mail", &json!({"n": 1})).await.unwrap();
    });
    let got = cache
        .queue_pop::<Value>("mail", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(got, Some(json!({"n": 1})));
    push.await.unwrap();
}
