# Research: mbr-cache-local (036)

The baseline is ThunderForge's `crates/thunderforge-server/src/mcp/grant.rs` (`TtlCache<K, V>`) and their spec 124 R1 decision. Spec 035's hub is the transport.

## R1: Sync cache, async announcements

**Decision**:
- `get`, `ticket`, `fill` and `clear` are synchronous and infallible, under a `std::sync::Mutex`.
- `forget` is `async`. It applies the forget locally before its first await, then awaits the announcement.

**Rationale**: a hit must cost nothing and can't fail. Announcing needs I/O and can fail, so that one call is async, and its local effect never depends on the network (FR-002, FR-006).

**Alternatives**:
- An async `get` buys nothing.
- A lock-free map is faster under contention, but adds a dependency for a cache this size.

## R2: The read-before-forget guard

**Decision**:
- The cache keeps a monotonic `u64` generation `g`.
- Every forget increments `g` and records `forgotten[digest] = g`.
- Every clear increments `g` and records `cleared_at = g`.
- `ticket(key)` returns `Ticket { digest, issued: g }`.
- `fill(ticket, value)` stores only if `forgotten[digest] <= issued` and `cleared_at <= issued`. Otherwise it counts `refused_fills` and drops the value.
- Recorded forget generations only need keeping while a ticket could still be outstanding. They are dropped after `max_load_time` (default 30 s, configurable).
  - A fill whose ticket is older than `max_load_time` is refused outright, so dropping the record can't let a stale fill through.

**Rationale**:
- A generation shared by the whole cache makes "forgot after the ticket" one comparison.
- Forgets that arrive from another replica bump the same generation, so the guard holds for them too (spec US2-3).
- Refusing old tickets bounds the memory.

**Alternatives**:
- One version per key would need a record for every key ever forgotten.
- Locking a key during its load serialises loads and still loses to a forget that arrives mid-load from another replica.
- Comparing timestamps is unsafe: a forget and a ticket within the same clock tick would compare equal.

## R3: What travels on the wire

**Decision**:
- Payload: `v1:<namespace>:<hex digest>[,<hex digest>...]`.
- Digest: `blake3::keyed_hash(salt, key_bytes)`, the first 16 bytes.
- The salt is per cache. Every replica gets it from the same config (`MBR_CACHE_<NAME>_SALT` or a mounted file, base64), as a `SecretBox`.
- Without a salt the cache works in local mode only, and `attach` refuses with `ConfigError::NoSalt`.
- Keys implement `CacheKey { fn key_bytes(&self) -> Cow<[u8]> }`, with impls for strings, byte arrays, integers, UUIDs and tuples.

**Rationale**:
- Anyone on the database can `LISTEN`. Without a salt, the hash of a token hash is still a stable identifier an outsider could match against a leaked table.
- 16 bytes keeps payloads small (~40 bytes each), and collisions are negligible at cache scale. A collision only causes an extra forget, never a wrong value.

**Alternatives**:
- Sending the key leaks secrets.
- Sending an opaque connection id, as ThunderForge does, needs a second lookup to find the keys. It doesn't generalise.

## R4: Gaps and clearing

**Decision**: the receive task handles each message by kind.
- `Received::Gap` (a reconnect, or the first connection) runs `clear()`. The clear bumps the generation, so loads already in flight are refused too.
- A malformed payload, a wrong version or an unknown namespace is counted in `bad_payloads` and dropped; nothing else happens.
- A lagged broadcast receiver (`RecvError::Lagged`) is treated as a gap.

**Rationale**:
- Spec FR-005: after a gap, the cache can't know what it missed. The lifetime still bounds the window if gap detection itself fails.
- A lagged receiver lost messages, which is the same situation as a gap.

## R5: Bound and eviction

**Decision**:
- `max_entries` is required, with no default; a sensible value depends on the use.
- On insert at the bound, expired entries are swept first.
- If the cache is still full, the entry stored longest ago is evicted. Entries are kept in a `BTreeMap<(stored_at, seq), digest>` beside the main map.

**Rationale**: spec US3-2. It is simple, and a lookup cache with short lifetimes doesn't need LRU accounting on every hit.

## R6: Batching

**Decision**:
- `forget_many(keys)` applies every forget locally, then announces them in as few payloads as fit under 8,000 bytes.
- Concurrent single forgets are not merged.

**Rationale**: covers spec edge case 4 (sign-out everywhere) without a background flusher.

## R7: Transport conformance

**Decision**: `testkit::invalidations_conformance(&a, &b, gap).await` takes two connected transports and a closure that causes a gap on `a`, and checks:
- a payload announced on one is received by the other;
- the announcer receives its own payload too;
- namespaces are separate;
- the gap closure produces `Gap`.

Splitting oversized batches is the cache's job (the wire module), so it is tested there, not per transport. (Implementation note: a function rather than the planned macro; it needs no code generation.)

It runs against `MemInvalidations` and `PgInvalidations`.

## R8: Where the Postgres transport lives

**Decision**: in `mbr-feed-postgres`, as `invalidations.rs` behind feature `invalidations`.
- It announces with `SELECT pg_notify($1, $2)` on the app pool.
- It receives through `hub.subscribe(channel)`.
- The channel is `mbr_cache_<namespace>`, validated like 035's identifiers.

**Rationale**: it needs the hub, and keeping it there means one listening connection per process by construction (035 FR-007).
