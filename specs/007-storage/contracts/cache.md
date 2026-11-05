# Contract: Cache

Implemented by `MemoryCache<C: Clock>` and `RedisCache`; verified by `cache_conformance!`.

## Keys

- `KeyNamespace::new(service)`: `service` matches `[a-z0-9-]{1,32}`.
- `area` matches `[a-z0-9_-]{1,32}`; `id`/`queue` are non-empty, ≤ 512 bytes, no whitespace or control characters. Violations → `CacheError::InvalidKey`.
- Physical key `<service>:<area>:<id>`; locks `<service>:lock:<id>`; queues `<service>:queue:<name>`. Both adapters format identically, so a test can inspect the Redis key space by name.

## Values

Serialised with `serde_json`; `set` with `ttl` of zero is `CacheError::InvalidKey("ttl must be > 0")`. `get` of a value that fails to deserialise returns `CacheError::Serde` (not `None`) and the adapter deletes the poisoned key.

## Operations

| Op | Semantics |
|---|---|
| `get` | `Ok(None)` on miss or after expiry. With `degrade_on_error` the Redis adapter returns `Ok(None)` and logs `warn!` on transport errors instead of `Unavailable`. |
| `set` | Overwrites; TTL rounded up to whole seconds (`SET key val EX secs`). Degraded mode turns transport errors into `Ok(())` + `warn!`. |
| `delete` | Returns `true` if a key existed. |
| `get_or_compute(area, id, ttl, f)` | Hit → value. Miss → `try_lock("compute:<area>:<id>", 10 s)`; holder runs `f` once, `set`s, releases. Non-holders poll `get` every 25 ms (`Clock`-driven in memory) up to the lock TTL, then run `f` themselves. Under 10 concurrent callers `f` runs once per process when the cache is reachable. If `f` errors, the lock is released and the error propagates to the holder; waiters time out and compute themselves. |
| `try_lock(id, ttl)` | `SET <service>:lock:<id> <token> NX EX <ttl>`; `Some(LockGuard)` on success, `None` when held. `LockGuard::release` runs the compare-and-delete script and returns `true` only if the lock still held our token (so a late holder cannot delete a newer lock). `Drop` spawns best-effort release when a runtime is available. |
| `queue_push(queue, item)` | `LPUSH`. |
| `queue_pop(queue, timeout)` | `BRPOP` with `timeout` rounded up to seconds (`0` → non-blocking `RPOP`); `Ok(None)` on timeout. `MemoryCache` uses a `Notify` and the fake clock is not consulted (bounded by real `timeout`). Never degraded. |

Compare-and-delete script:

```lua
if redis.call("GET", KEYS[1]) == ARGV[1] then return redis.call("DEL", KEYS[1]) else return 0 end
```

## Connection

Exactly one `redis::aio::ConnectionManager` per `RedisCache`, created once in `connect`; `RedisCache` is `Clone` and shares it. `CLIENT LIST` against a Redis container shows one connection per `RedisCache` instance plus one per in-flight `BRPOP` (blocking pops use a dedicated multiplexed connection so they do not stall the shared manager). TLS: scheme must be `rediss://` unless loopback or `danger_plaintext` (research R4).

## Health

`HealthCheck::name()` = `"redis"`; `check()` = `PING` within 1 s → `Status::Up`, otherwise `Status::Degraded("redis: unreachable")`. Adopters register it with `HealthChecks::soft`; the guide says so. The memory adapter is always `Up`.

## Spans

`cache.get`, `cache.set`, `cache.delete`, `cache.get_or_compute`, `cache.lock`, `cache.unlock`, `cache.queue_push`, `cache.queue_pop` with `db.system = "redis"` (`"memory"`), `cache.area`, `cache.hit` (bool) on `get`. No values, no URL.

## Errors → ApiError (feature `errors`)

`Unavailable` → 503 `unavailable`; `InvalidKey` → 400 `invalid_key`; `Serde`, `Config`, `Other` → 500 `internal`.
