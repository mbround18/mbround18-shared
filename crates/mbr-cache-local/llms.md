## Purpose
A bounded in-process cache with a lifetime per entry whose forgets reach every replica: `LocalCache::<K, V>::builder(name).ttl(..).max_entries(..).salt(Salt::from_env("MBR_CACHE_GRANTS_SALT")?).build()` gives an `Arc<LocalCache>`; `get_or_load(&key, load)` takes a `Ticket` before the load, and `fill` refuses the value if the key was forgotten or the cache cleared after the ticket (or the load took longer than `max_load_time`, 30 s), so a value read before a revoke is never stored after it; `forget(&key)` forgets locally at once and then announces keyed-BLAKE3 digests (16 bytes, salted) through the attached `Invalidations` transport; `attach(&cache, transport)` applies other replicas' forgets and clears the cache on a delivery gap.

## When not to use
- Do not use it as shared state between replicas; each process has its own entries. For one cache shared by all, use `mbr-cache-redis`.
- Do not fill it with `ticket`/`fill` by hand unless you take the ticket before the read; `get_or_load` does this for you.
- Do not attach a transport without the same salt on every replica; forgets would not match. A cache without a salt is local only (`AttachError::NoSalt`).
- Do not rely on forgets alone for security; the lifetime still bounds a forget that was lost, so keep the TTL short (seconds) for authorisation data.

## Features
| Feature | Default | Adds |
|---|---|---|
| `mem` | no | `MemInvalidations` (`bus()`, `pair()`, `drop_next`, `fail_next`, `gap`, `inject`) |
| `testkit` | no | `testkit::invalidations_conformance(&a, &b, gap)`, the checks every transport runs; implies `mem` |
| `otel` | no | observable counters `mbr_cache.hits`, `.misses`, `.forgets_local`, `.forgets_remote`, `.refused_fills`, `.clears`, `.evictions`, `.bad_payloads`, labelled `cache=<name>` |
| `uuid` | no | `CacheKey` for `uuid::Uuid` |

## Environment
None read by the crate. By convention the salt is 32 bytes of standard base64 in `MBR_CACHE_<NAME>_SALT` (`Salt::from_env`) or a mounted secret file (`Salt::from_file`), the same on every replica.

## Wiring example
```rust,ignore
let grants = LocalCache::<str, Grant>::builder("grants")
    .ttl(Duration::from_secs(5))
    .max_entries(10_000)
    .salt(Salt::from_env("MBR_CACHE_GRANTS_SALT")?)
    .build()?;
let _receiving = attach(&grants, PgInvalidations::new(pool.clone(), &hub)).await?;   // keep the handle

let grant = grants.get_or_load(&token_hash, || store.grant(&token_hash)).await?;
// On revoke, in the same request:
store.revoke(&token_hash).await?;
grants.forget(&token_hash).await?;   // gone here now, on every replica within ~100 ms
```

## Test adapter
`MemInvalidations::pair()` connects caches in one process; `mbr_testkit::FakeClock` drives lifetimes and `max_load_time` (`.clock(clock.clone())`). `tests/guard.rs` checks every order of ticket, forget, clear and fill; `testkit::invalidations_conformance` checks a transport (`mbr-feed-postgres` runs it on Postgres).
