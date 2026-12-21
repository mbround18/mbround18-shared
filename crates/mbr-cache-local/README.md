# mbr-cache-local

A bounded in-process cache whose forgets reach every replica. A hit costs no I/O; a revoke
ends the cached value everywhere within moments, not at the end of its lifetime.

```toml
[dependencies]
mbr-cache-local = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
mbr-feed-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["invalidations"] }
```

- `LocalCache::builder("grants").ttl(..).max_entries(..).salt(..).build()`.
- `get_or_load(key, load)`: a value read before a `forget` of its key, here or on another
  replica, is returned to the caller but never stored.
- `forget(key)` forgets here at once, then announces a salted digest of the key, never the
  key itself.
- `attach(&cache, transport)`: Postgres (`PgInvalidations`) or in-process
  (`MemInvalidations`, feature `mem`). A lost connection clears the cache.

Guide: [`docs/guides/cache-local.md`](../../docs/guides/cache-local.md). Spec:
[`specs/036-cache-invalidation`](../../specs/036-cache-invalidation/spec.md).
