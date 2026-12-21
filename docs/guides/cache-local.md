# A local cache that forgets everywhere: `mbr-cache-local`

Use `mbr-cache-local` when a lookup on a hot path (a token's grant, a session, a permission set)
is worth keeping in memory for a few seconds, and ending the thing behind it (a revoke, a
logout, a role change) must take effect on every replica at once, not when the entry expires.

## `mbr-cache-local` or `mbr-cache-redis`?

| | `mbr-cache-local` | `mbr-cache-redis` |
|---|---|---|
| A hit costs | a mutex and a clone | a network round trip |
| Entries are | per process | shared by every replica |
| A forget reaches other replicas | through a transport (Postgres `NOTIFY`) | at once, there is one copy |
| Good for | small, hot, short-lived lookups | large values, values that are expensive to build, shared counters |

## The guard: why `get_or_load` is the default

The race this prevents: a request reads a grant from the database, another request revokes it
and forgets the key, and then the first request stores the grant it read. The revoked grant is
back in the cache for a whole lifetime.

`get_or_load` takes a ticket before the load. When the load returns, the value is stored only
if no forget of that key and no clear came after the ticket, and the load took less than
`max_load_time` (30 s). Otherwise the caller still gets the value it read (it was true when
read) but the cache doesn't keep it. Forgets that arrive from other replicas count too.

```rust,ignore
let grant = grants.get_or_load(&token_hash, || store.grant(&token_hash)).await?;
```

Use `ticket` and `fill` directly only when the load can't be a closure, and take the ticket
before you start reading.

## Salt, and setting up replicas

Replicas tell each other which keys to forget by a digest of the key: BLAKE3 keyed with a
32-byte salt, cut to 16 bytes. Neither keys nor digests appear in logs, spans or metrics.
Every replica of a cache must use the same salt:

```sh
openssl rand -base64 32    # once; store it as a secret
```

```rust,ignore
let grants = LocalCache::<str, Grant>::builder("grants")     // [a-z0-9_]{1,40}: the namespace
    .ttl(Duration::from_secs(5))
    .max_entries(10_000)
    .salt(Salt::from_env("MBR_CACHE_GRANTS_SALT")?)          // or Salt::from_file(path)
    .build()?;

let hub = PgListenerHub::start(&pool).await?;                // shared with feeds, one per process
let _receiving = attach(&grants, PgInvalidations::new(pool.clone(), &hub)).await?;
```

Keep the `AttachHandle`: dropping it stops receiving forgets. The cache named `grants` uses
the Postgres channel `mbr_cache_grants`. Caches with different names don't see each other's
forgets.

## Forgetting

```rust,ignore
store.revoke(&token_hash).await?;
grants.forget(&token_hash).await?;
```

`forget` forgets locally when it is called, before the returned future runs, then announces.
If the announcement fails, the call returns the error and the local forget still holds; other
replicas keep the entry until its lifetime ends. `forget_many` sends up to 190 keys per
notification.

## What a gap does

When a transport can't promise it delivered everything (the listener reconnected, or a cache
fell behind on its receiver), the cache clears itself, and loads already in flight are refused.
A reconnect therefore costs a round of misses, never a stale entry. The lifetime is the last
line of defence for a forget lost without a gap, so keep it short for authorisation data.

## Worked example: ThunderForge's grant cache

ThunderForge's MCP tool calls look up the grant for the caller's token on every call. Before,
a `TtlCache` held grants for 5 s, and nothing forgot them on revoke: a disconnected client kept
working on every replica until expiry. With this crate:

1. The grant lookup becomes `grants.get_or_load(&token_hash, ..)`.
2. Every path that ends a grant (revoke, disconnect, refresh-token reuse) calls
   `grants.forget(&token_hash)` in the same request.
3. Each replica attaches the cache to the process's `PgListenerHub`, which the world-event feed
   already uses, so it costs no extra connection.

The trust window becomes "until revoked" (about 100 ms across replicas) instead of "until the
TTL".

## Testing

`MemInvalidations::pair()` connects caches in one process, and `drop_next`, `fail_next`, `gap`
and `inject` script the transport. Give the cache a `mbr_testkit::FakeClock` with `.clock(..)`
to test lifetimes without sleeping. To test your own transport, run
`mbr_cache_local::testkit::invalidations_conformance`.
