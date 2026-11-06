## Purpose
Cache port plus Redis adapter. `KeyNamespace::new(service)` makes every physical key `<service>:<area>:<id>` (locks `<service>:lock:<id>`, queues `<service>:queue:<name>`) and rejects bad names before I/O. The `Cache` trait gives `get`/`set` with a mandatory TTL, `delete`, single-flight `get_or_compute` (a `compute:<area>:<id>` lock for 10 s, waiters poll every 25 ms and compute themselves if the holder vanishes), `try_lock` returning a compare-and-delete `LockGuard`, and FIFO `queue_push`/`queue_pop` with timeout. `CacheError` maps to 503 `unavailable`, 400 `invalid_key` or 500 `internal`; a poisoned (undeserialisable) value is deleted and reported as `Serde`. Every adapter implements `HealthCheck`.

## When not to use
- Do not use a cache as the source of truth; `Unavailable` is retryable by design and callers must fall back to the store.
- Do not use `queue_*` for durable work; it is a Redis list without acknowledgements. Use NATS JetStream or `mbr-store-postgres` jobs when a message must survive a crash.
- Do not connect to Redis over plaintext off-loopback; the `redis` adapter requires TLS unless `danger_plaintext` is set at runtime.
- Do not hold a `LockGuard` across an `await` longer than its TTL; release it explicitly and check the `bool` (false means the lock had already expired and someone else may hold it).

## Features
- `redis`: `RedisCache`/`RedisCacheBuilder`/`RedisConfig` over one `redis::aio::ConnectionManager` (TLS required outside loopback, `SET NX EX` locks, `LPUSH`/`BRPOP` queues, `HealthCheck` named `redis`), plus `classify` for `redis::RedisError`.
- `mem`: `MemoryCache<C: Clock>` with the same semantics for tests and local development.
- `errors`: `From<CacheError> for mbr_errors::ApiError`.
- `integration`: Testcontainers-backed Redis tests (run with `make test-integration`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `REDIS_URL` | required by the `redis` adapter | `rediss://` or loopback `redis://`; read through `mbr-config` as a secret |
| `REDIS_DANGER_PLAINTEXT` | `false` | Allow `redis://` to a non-loopback host |
| `REDIS_DEGRADE_ON_ERROR` | `false` | `get`/`set`/`delete` log a warning and answer `None`/`()`/`false` on transport errors instead of `Unavailable`; locks and queues never degrade |

## Wiring example
```rust
use std::time::Duration;
use mbr_cache_redis::{Cache, RedisCache, RedisConfig};

async fn demo() -> mbr_cache_redis::Result<()> {
    let cache = RedisCache::builder("billing")                       // keys: billing:<area>:<id>
        .degrade_on_error(true)                                      // misses instead of errors while Redis is away
        .connect(RedisConfig::from_env()?)                           // REDIS_URL, rediss:// off loopback
        .await?;                                                     // register `cache.clone()` as a *soft* health check
    let ttl = Duration::from_secs(60);
    let plan: String = cache
        .get_or_compute("plan", "customer-42", ttl, || async { Ok::<_, mbr_cache_redis::CacheError>("pro".to_owned()) })
        .await?;                                                        // one computation under contention
    assert_eq!(plan, "pro");
    if let Some(guard) = cache.try_lock("nightly-rollup", Duration::from_secs(30)).await? {
        // do the work exactly once across replicas
        let _released = guard.release().await?;
    }
    cache.queue_push("emails", &"welcome:42".to_owned()).await?;
    let next: Option<String> = cache.queue_pop("emails", Duration::from_millis(500)).await?;
    assert_eq!(next.as_deref(), Some("welcome:42"));
    Ok(())
}
```

## Test adapter
`MemoryCache::new(service, FakeClock)` (feature `mem`; `MemoryCache::new("billing", SystemClock)` also serves single-replica development) expires values and locks against the fake clock and exposes `raw`/`set_raw`/`lock_held` to plant poisoned values or inspect locks. `mbr_store_testkit::cache_conformance!(|| async { (cache, clock) })` runs 11 rows: round-trip, miss, TTL, delete, single-flight under 10 tasks, error propagation releasing the lock, exclusive locks, compare-and-delete release, FIFO queue with timeout, poisoned value, key validation. Against a real server, `mbr_store_testkit::containers::redis()` (feature `integration`) starts Redis 7 and `RedisCache::builder("t-1").connect(RedisConfig::new(redis.url.clone()))` runs the same rows; give every factory call its own service name so concurrent tests do not share keys.
