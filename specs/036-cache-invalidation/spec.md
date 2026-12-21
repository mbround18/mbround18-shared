# Feature Specification: mbr-cache-local, cache entries forgotten across every replica

**Feature Branch**: `035-pg-change-feed` (specs 035 and 036 land together)

**Created**: 2026-12-21

**Status**: Draft

**Input**: ThunderForgeVTT's answer to "what should be shared" (2026-12-21), from their spec 124 (research R1), adopted by the owner the same day. It is not blocking. It reuses spec 035's single listening connection per process.

## Context

A service often caches a lookup for a few seconds to keep a hot path cheap. ThunderForge caches the grant behind each assistant token for 5 s, so tool calls don't read the database every time. The cost shows up when something ends:
- A person revokes an assistant, but the cached grant keeps working until it expires.
- That happens on every replica, not just the one that handled the revoke.
- ThunderForge's cache had a `forget`, but only tests called it.

The fix is to forget the entry at once, both on the process that ended it and on every other replica, by announcing the key over the database's notification channel. That has one trap. A request that read the old value just before the forget can store it again just after, and the revoked grant comes back for a full cache lifetime. The cache must refuse that store.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Ending something stops it everywhere, at once (Priority: P1)

A service developer caches a lookup. When something ends (a revoked token, a removed member, a changed permission), the code that ends it forgets the key. The entry is gone from that process immediately and from every other replica within moments, rather than when its lifetime runs out.

**Why this priority**: It is the feature. A revocation that takes effect "within a few seconds" on some replicas is a security gap.

**Independent Test**: Two processes share an invalidation channel. Both cache a value; one forgets the key. The other's next read misses within 100 ms.

**Acceptance Scenarios**:

1. **Given** a cached entry, **When** the process forgets its key, **Then** the next read on that process misses.
2. **Given** two replicas caching the same key, **When** one forgets it, **Then** the other's reads miss within 100 ms.
3. **Given** a replica whose notification connection was down when a forget was announced, **When** it reconnects, **Then** it clears every cached entry, because it can't know what it missed.
4. **Given** a forget announced with the database unreachable, **When** the announcement fails, **Then** the caller learns it failed, and the local forget has still happened.

---

### User Story 2 - A stale read can't come back (Priority: P1)

A request reads a value from the database, a forget for that key happens while the request is still running, and then the request tries to cache what it read. The cache refuses, so the forgotten value is never served again.

**Why this priority**: Without this guard, the forget can be undone by bad timing.

**Independent Test**: A deterministic interleaving with a fake clock: begin a read for key K, forget K, then store the read's value. The store is refused and the next read misses.

**Acceptance Scenarios**:

1. **Given** a read that began before a forget of K, **When** it stores its value after the forget, **Then** the store is refused.
2. **Given** a read that began after the forget, **When** it stores its value, **Then** the store is accepted.
3. **Given** a forget received from another replica, **When** a read that began earlier stores its value, **Then** the store is refused, as with a local forget.
4. **Given** a cache cleared after a reconnect, **When** a read that began before the clear stores its value, **Then** the store is refused.

---

### User Story 3 - A cache that stays small and cheap (Priority: P2)

Entries expire after a set lifetime, the cache has an upper size, and reads cost no database work. Operators see hits, misses and forgets.

**Why this priority**: A cache that grows without bound, or can't be observed, becomes a problem of its own.

**Independent Test**: With a fake clock, entries expire at their lifetime; filling past the bound evicts; counters match the operations.

**Acceptance Scenarios**:

1. **Given** an entry stored at time T with lifetime L, **When** it is read at T + L, **Then** it misses.
2. **Given** a cache at its size bound, **When** a new entry is stored, **Then** expired entries are dropped first, then the oldest entries, and the cache never exceeds its bound.
3. **Given** a running cache, **When** an operator reads its metrics, **Then** they see hits, misses, local forgets, remote forgets, refused stores and clears, with no key in any label or log.

---

### User Story 4 - Choose how invalidations travel (Priority: P3)

Invalidations travel through a port. Postgres notifications on spec 035's listener are the first transport, and an in-memory one serves tests. Another transport, such as Redis, can be added without changing the cache.

**Why this priority**: Not every service is on Postgres; tests need no database.

**Independent Test**: The same cross-replica tests pass against the in-memory transport and, in an integration test, against Postgres.

**Acceptance Scenarios**:

1. **Given** two caches on the in-memory transport, **When** one forgets a key, **Then** the other forgets it.
2. **Given** two processes on Postgres, **When** one forgets a key, **Then** the other forgets it, over the one listening connection that spec 035's feed also uses.
3. **Given** a cache with no transport, **When** it forgets, **Then** only the local process forgets, as a plain cache.

### Edge Cases

- A replica receives its own announcement: forgetting twice is harmless.
- Keys are secrets or derived from them (a token hash): they travel in notifications, so the transport carries only an opaque digest of the key, never the key itself, and keys never appear in logs or metrics.
- A notification payload is malformed or oversized: it is dropped and counted, never trusted.
- Many forgets at once (a sign-out everywhere): the announcements coalesce or batch, within the transport's payload limit.
- A forget for a key that isn't cached: it still blocks stale stores for that key.
- The process's clock jumps: lifetimes use a monotonic clock.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The cache MUST support get, put and forget by key, with a lifetime per cache and an upper bound on entries.
- **FR-002**: A forget MUST take effect locally before it returns and MUST be announced to every other replica on the configured transport.
- **FR-003**: A replica MUST apply a forget it receives exactly as a local one.
- **FR-004**: A store MUST be refused when a forget, or a clear, of that key happened after the read the value came from began. The API MUST make that guard the default way to fill the cache, not an optional extra.
- **FR-005**: When the transport reports that it may have missed announcements (a reconnect), the cache MUST clear every entry.
- **FR-006**: A failed announcement MUST be reported to the caller; the local forget MUST still hold.
- **FR-007**: Announcements MUST carry an opaque digest of the key, never the key; payloads MUST be validated and bounded.
- **FR-008**: Invalidation transport MUST be a port, with a Postgres adapter on spec 035's listener and an in-memory adapter for tests.
- **FR-009**: The cache MUST expose counters for hits, misses, local forgets, remote forgets, refused stores and clears, readable in process and as OpenTelemetry metrics, with fixed labels only.
- **FR-010**: Lifetimes MUST use a monotonic clock that tests can replace.
- **FR-011**: Several caches in one process MUST be able to share one transport, each with its own channel or namespace.

### Key Entities

- **Local cache**: entries with a stored-at time, a lifetime and a size bound.
- **Read ticket**: proof of when a read began, checked when its value is stored.
- **Invalidation**: a namespace and a key digest, announced to other replicas.
- **Invalidation transport**: the port that announces and receives invalidations, and reports possible gaps.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: After a forget, no replica serves the forgotten entry more than 100 ms later while its notification connection is up, and none serves it after a reconnect.
- **SC-002**: In a deterministic test of every ordering of read, forget and store, a value read before a forget is never served after it.
- **SC-003**: A cache hit costs no database work.
- **SC-004**: ThunderForge replaces its grant cache and its forget-and-notify plumbing with this crate, and its revocation tests pass.
- **SC-005**: No key, and no value, appears in any log line, span or metric label.

## Assumptions

- The cached data's source of truth is a database the service already reads; the cache only shortens repeated reads.
- Lifetimes are short (seconds to minutes); the cache is not a store.
- Replicas share one database, so Postgres notifications reach all of them.
- One process may hold many caches; spec 035's single listener serves all their channels.

## Out of Scope

- A distributed cache whose values are shared between replicas: that is `mbr-cache-redis`.
- Write-through or read-through loaders beyond the guarded fill.
- Wiring it into `mbr-auth-server`'s token lookups: a follow-up once this lands.
