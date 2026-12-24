# mbr-cache-redis

Cache port with Redis adapter: namespaced keys, TTL get/set, `get_or_compute` with a lock, exclusive locks and FIFO queues.

```toml
[dependencies]
mbr-cache-redis = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["redis", "errors"] }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).

## Redis adapter

```rust
use mbr_cache_redis::{RedisCache, RedisConfig};

let cache = RedisCache::builder("billing")       // keys become billing:<area>:<id>
    .degrade_on_error(true)                      // get/set/delete log and carry on when Redis is away
    .connect(RedisConfig::from_env()?)           // REDIS_URL (or _FILE / _BASE64)
    .await?;
health.register_soft(cache.clone());             // PING → Up, otherwise Degraded("redis: unreachable")
```

- One `redis::aio::ConnectionManager` per `RedisCache`; clones share it and reconnect with exponential back-off (capped at 5 s). Blocking `queue_pop` takes a connection of its own so it never stalls the shared one.
- `rediss://` (or `valkeys://`) is required for any host other than `localhost`, `127.0.0.0/8` or `::1`. `redis://` to another host is a `CacheError::Config` naming the host, unless `REDIS_DANGER_PLAINTEXT=true` or `.danger_plaintext(true)`.
- Locks are `SET NX EX` with a random 16-byte token; `LockGuard::release` runs a compare-and-delete script, so a guard whose TTL already expired cannot delete a newer holder's lock.
- TTLs and pop timeouts are rounded up to whole seconds (Redis `EX` / `BRPOP` granularity).
- With `degrade_on_error`, `get` answers `Ok(None)`, `set` `Ok(())` and `delete` `Ok(false)` on transport errors, each with one `warn!`. Locks and queues always surface `Unavailable`.
- Register the health check as **soft**: a cache outage must not fail readiness.

### Migrating from a per-request `Client::open`

Services that called `redis::Client::open(url)` inside handlers paid a TCP (and TLS) handshake on every request and leaked connections under load. Build one `RedisCache` at startup, store it in your Axum state and clone it where needed; `RedisConfig::from_env` reads the same `REDIS_URL`. Keys gain the `<service>:<area>:` prefix, so either keep the old names as `area`/`id` pairs or let the TTL drain the old keyspace.

## Memory adapter

`MemoryCache::new(service, clock)` (feature `mem`) implements the same contract against an injected `Clock`, for tests and single-replica development.
