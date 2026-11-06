//! `Cache` contract rows (`contracts/cache.md`).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mbr_cache_redis::{Cache, CacheError};
use mbr_testkit::FakeClock;
use serde_json::{Value, json};

/// Bounds every row needs: the cache is shared across spawned tasks in the contention rows.
pub trait TestCache: Cache + Clone + Send + Sync + 'static {}
impl<C: Cache + Clone + Send + Sync + 'static> TestCache for C {}

/// Advance the fake clock and, if the adapter runs on real time, wait once for about a second.
async fn expire<C: Cache>(cache: &C, clock: &FakeClock, area: &str, id: &str, ttl: Duration) {
    clock.advance(ttl + Duration::from_secs(1));
    if cache.get::<Value>(area, id).await.expect("get").is_some() {
        tokio::time::sleep(ttl + Duration::from_millis(500)).await;
    }
}

/// Run every row against fresh caches from `factory`.
pub async fn cache_suite<C, F, Fut>(factory: F)
where
    C: TestCache,
    F: Fn() -> Fut,
    Fut: Future<Output = (C, FakeClock)>,
{
    macro_rules! run {
        ($($case:ident),* $(,)?) => { $( { let (c, k) = factory().await; $case(&c, &k).await; } )* };
    }
    run!(
        set_get_roundtrip,
        miss_is_none,
        ttl_expires_with_clock,
        delete_reports_existence,
        get_or_compute_runs_once_under_contention,
        get_or_compute_propagates_error_and_releases_lock,
        try_lock_is_exclusive,
        lock_release_is_compare_and_delete,
        queue_fifo_and_timeout,
        poisoned_value_is_serde_error_and_deleted,
        invalid_keys_rejected,
    );
}

/// `set` then `get` returns an equal value.
pub async fn set_get_roundtrip<C: TestCache>(cache: &C, _clock: &FakeClock) {
    let v = json!({"name": "ada", "n": 42});
    cache
        .set("profile", "u-1", &v, Duration::from_secs(60))
        .await
        .expect("set");
    let got: Option<Value> = cache.get("profile", "u-1").await.expect("get");
    assert_eq!(got, Some(v));
}

/// A key that was never set is `Ok(None)`.
pub async fn miss_is_none<C: TestCache>(cache: &C, _clock: &FakeClock) {
    let got: Option<Value> = cache.get("profile", "nobody").await.expect("get");
    assert_eq!(got, None);
}

/// A value disappears once its TTL passes.
pub async fn ttl_expires_with_clock<C: TestCache>(cache: &C, clock: &FakeClock) {
    let ttl = Duration::from_secs(1);
    cache.set("ttl", "k", &json!(1), ttl).await.expect("set");
    assert_eq!(
        cache.get::<Value>("ttl", "k").await.expect("get"),
        Some(json!(1))
    );
    expire(cache, clock, "ttl", "k", ttl).await;
    assert_eq!(cache.get::<Value>("ttl", "k").await.expect("get"), None);
}

/// `delete` says whether something was there.
pub async fn delete_reports_existence<C: TestCache>(cache: &C, _clock: &FakeClock) {
    cache
        .set("d", "k", &json!("v"), Duration::from_secs(60))
        .await
        .expect("set");
    assert!(cache.delete("d", "k").await.expect("delete 1"));
    assert!(!cache.delete("d", "k").await.expect("delete 2"));
    assert!(!cache.delete("d", "never").await.expect("delete 3"));
}

/// Ten concurrent callers of `get_or_compute` on one empty key run the closure once.
pub async fn get_or_compute_runs_once_under_contention<C: TestCache>(
    cache: &C,
    _clock: &FakeClock,
) {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for _ in 0..10 {
        let cache = cache.clone();
        let runs = Arc::clone(&runs);
        tasks.push(tokio::spawn(async move {
            cache
                .get_or_compute("goc", "shared", Duration::from_secs(60), || async move {
                    runs.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    Ok(json!({"answer": 42}))
                })
                .await
        }));
    }
    for t in tasks {
        let v = t.await.expect("join").expect("get_or_compute");
        assert_eq!(v, json!({"answer": 42}));
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1, "closure ran more than once");
    assert_eq!(
        cache.get::<Value>("goc", "shared").await.expect("get"),
        Some(json!({"answer": 42}))
    );
}

/// A failing closure surfaces its error, caches nothing and frees the compute lock.
pub async fn get_or_compute_propagates_error_and_releases_lock<C: TestCache>(
    cache: &C,
    _clock: &FakeClock,
) {
    let err = cache
        .get_or_compute::<Value, _, _>("goc", "boom", Duration::from_secs(60), || async {
            Err(CacheError::Config("compute failed".into()))
        })
        .await
        .expect_err("error must propagate");
    assert!(matches!(err, CacheError::Config(_)), "got {err:?}");
    assert_eq!(cache.get::<Value>("goc", "boom").await.expect("get"), None);
    let guard = cache
        .try_lock("compute:goc:boom", Duration::from_secs(10))
        .await
        .expect("try_lock")
        .expect("compute lock must have been released");
    assert!(guard.release().await.expect("release"));
}

/// Only one `try_lock` on an id succeeds until the holder releases.
pub async fn try_lock_is_exclusive<C: TestCache>(cache: &C, _clock: &FakeClock) {
    let ttl = Duration::from_secs(60);
    let first = cache
        .try_lock("job-1", ttl)
        .await
        .expect("lock 1")
        .expect("first lock");
    assert!(
        cache
            .try_lock("job-1", ttl)
            .await
            .expect("lock 2")
            .is_none()
    );
    assert!(
        cache
            .try_lock("job-2", ttl)
            .await
            .expect("lock other")
            .is_some(),
        "different id is independent"
    );
    assert!(first.release().await.expect("release"));
    assert!(
        cache
            .try_lock("job-1", ttl)
            .await
            .expect("lock 3")
            .is_some()
    );
}

/// A guard whose lock expired cannot delete the lock a newer holder took.
pub async fn lock_release_is_compare_and_delete<C: TestCache>(cache: &C, clock: &FakeClock) {
    let ttl = Duration::from_secs(1);
    let stale = cache
        .try_lock("cad", ttl)
        .await
        .expect("lock 1")
        .expect("first lock");
    clock.advance(ttl + Duration::from_secs(1));
    let fresh = if let Some(g) = cache
        .try_lock("cad", Duration::from_secs(60))
        .await
        .expect("lock 2")
    {
        g
    } else {
        tokio::time::sleep(ttl + Duration::from_millis(500)).await;
        cache
            .try_lock("cad", Duration::from_secs(60))
            .await
            .expect("lock 2b")
            .expect("lock must expire")
    };
    assert!(
        !stale.release().await.expect("stale release"),
        "stale guard deleted a newer lock"
    );
    assert!(
        cache
            .try_lock("cad", Duration::from_secs(60))
            .await
            .expect("lock 3")
            .is_none(),
        "fresh lock was lost"
    );
    assert!(fresh.release().await.expect("fresh release"));
}

/// Queues are FIFO; `pop` honours its timeout and wakes on a later push.
pub async fn queue_fifo_and_timeout<C: TestCache>(cache: &C, _clock: &FakeClock) {
    for i in 1..=3 {
        cache.queue_push("mail", &json!(i)).await.expect("push");
    }
    for i in 1..=3 {
        let got: Option<Value> = cache
            .queue_pop("mail", Duration::from_secs(1))
            .await
            .expect("pop");
        assert_eq!(got, Some(json!(i)));
    }
    let started = std::time::Instant::now();
    let none: Option<Value> = cache
        .queue_pop("mail", Duration::from_millis(200))
        .await
        .expect("pop timeout");
    assert_eq!(none, None);
    assert!(
        started.elapsed() >= Duration::from_millis(150),
        "returned too early"
    );
    let none: Option<Value> = cache
        .queue_pop("mail", Duration::ZERO)
        .await
        .expect("pop 0");
    assert_eq!(none, None);

    let pusher = cache.clone();
    let push = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        pusher.queue_push("mail", &json!("late")).await
    });
    let got: Option<Value> = cache
        .queue_pop("mail", Duration::from_secs(3))
        .await
        .expect("pop waits");
    push.await.expect("join").expect("push");
    assert_eq!(got, Some(json!("late")));
}

/// A stored value the caller's type cannot read is `Serde`, and the key is removed.
pub async fn poisoned_value_is_serde_error_and_deleted<C: TestCache>(
    cache: &C,
    _clock: &FakeClock,
) {
    cache
        .set("p", "k", &json!("not-a-number"), Duration::from_secs(60))
        .await
        .expect("set");
    let err = cache.get::<u64>("p", "k").await.expect_err("type mismatch");
    assert!(matches!(err, CacheError::Serde(_)), "got {err:?}");
    assert_eq!(cache.get::<Value>("p", "k").await.expect("get"), None);
    assert!(!cache.delete("p", "k").await.expect("delete"));
}

/// Malformed areas, ids, queue names and a zero TTL are `InvalidKey` before any I/O.
pub async fn invalid_keys_rejected<C: TestCache>(cache: &C, _clock: &FakeClock) {
    fn invalid<T: std::fmt::Debug>(r: Result<T, CacheError>, what: &str) {
        match r {
            Err(CacheError::InvalidKey(_)) => {}
            other => panic!("{what}: expected InvalidKey, got {other:?}"),
        }
    }
    invalid(cache.get::<Value>("Bad Area", "x").await, "area with space");
    invalid(cache.get::<Value>("", "x").await, "empty area");
    invalid(cache.get::<Value>("ok", "has space").await, "id with space");
    invalid(cache.get::<Value>("ok", "").await, "empty id");
    invalid(cache.get::<Value>("ok", &"x".repeat(513)).await, "long id");
    let err = cache
        .set("ok", "x", &json!(1), Duration::ZERO)
        .await
        .expect_err("zero ttl");
    assert!(
        matches!(err, CacheError::InvalidKey(ref m) if m == "ttl must be > 0"),
        "got {err:?}"
    );
    invalid(cache.delete("ok", "tab\tid").await, "control char");
    invalid(
        cache.try_lock("sp ace", Duration::from_secs(1)).await,
        "lock id",
    );
    invalid(cache.queue_push("", &json!(1)).await, "empty queue");
    invalid(
        cache.queue_pop::<Value>("q q", Duration::ZERO).await,
        "queue with space",
    );
    assert!(cache.get::<Value>("snake_area-1", "a:b/c").await.is_ok());
}
