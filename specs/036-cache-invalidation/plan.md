# Implementation Plan: mbr-cache-local, cache entries forgotten across every replica

**Branch**: `035-pg-change-feed` (specs 035 and 036 are planned together) | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/036-cache-invalidation/spec.md`

## Summary

One new crate, `mbr-cache-local`, and one module added to spec 035's `mbr-feed-postgres`.

**`mbr-cache-local`**: the cache and its ports, with no database.
- `LocalCache<K, V>`: a bounded in-process map with a lifetime per cache, on the `mbr_testkit::Clock` (monotonic `instant()`), so tests run on a fake clock.
- **The guard (R2):**
  - The cache keeps a generation counter for the whole cache, plus the generation of each key's last forget.
  - `cache.ticket(&key)` is taken before reading the database. `cache.fill(ticket, value)` stores the value only if no forget or clear of that key happened since the ticket.
  - The simplest way to fill the cache, `get_or_load(key, loader)`, goes through the ticket, so it is the default (FR-004).
- **The port:** `Invalidations` announces and receives `Invalidation { namespace, digest }` and reports gaps. `forget` applies the forget locally first, then announces it, and returns the announcement's result (FR-006).
- **Digests:** each cache has its own random 32-byte salt, shared by every replica through config. A key's digest is a keyed BLAKE3 hash of its encoded bytes with that salt, so the wire carries no key and no hash an outsider could recompute (R3). `LocalCache` stores entries under their digest, so a received invalidation finds the entry directly.
- **Transports:**
  - `MemInvalidations`: an in-process bus with feature `mem`. It can drop messages and report gaps, for tests.
  - Plain local mode: a cache with no transport at all.
- **Metrics:** counters `hits`, `misses`, `forgets_local`, `forgets_remote`, `refused_fills`, `clears`, `evictions`, `bad_payloads`. With feature `otel`, these become instruments labelled with the cache name.

**`mbr-feed-postgres`**, new feature `invalidations`:
- `PgInvalidations` announces with `pg_notify(channel, payload)` on the app pool.
- It receives through 035's `PgListenerHub`, which carries payloads and `Notice::Gap`, so a cache in this process uses no extra connection (FR-008, 035 FR-007).

**First consumers:**
- ThunderForge's grant cache.
- Later, `mbr-auth-server`'s token lookups. That wiring is out of scope.

## Technical Context

**Language/Version**: Rust 2024, the workspace toolchain.

**Primary Dependencies**:
- `mbr-cache-local`:
  - `blake3` (keyed hash), `mbr-testkit` (the `Clock` trait), `tokio` (`sync`, `rt`, for the receive task and the mem bus), `thiserror`, `tracing`, `secrecy` (the salt).
  - With feature `otel`: `opentelemetry`.
- `mbr-feed-postgres`, feature `invalidations`: `mbr-cache-local` (a dependency of the adapter, not the other way round).

All are already workspace dependencies.

**Storage**: in-process only.

**Testing**:
- Deterministic core tests on `mbr_testkit::FakeClock` with the `mem` bus. They cover:
  - every ordering of ticket, forget, clear and fill (SC-002);
  - expiry, the size bound and eviction order;
  - gaps clearing the cache;
  - malformed payloads;
  - two caches on one bus (US1, US4).
- Postgres integration tests, feature `integration`:
  - two hubs on one database: a forget on one reaches the other within 100 ms (SC-001);
  - a listener killed with `pg_terminate_backend` clears the cache;
  - a forget announced with the database down still forgets locally and returns an error.

**Target Platform**: Linux servers on tokio.

**Project Type**: library crate plus an adapter module.

**Performance Goals**:
- A hit takes one hash, one lock and one map lookup, well under 1 µs.
- A hit does no I/O (SC-003).
- Remote forgets apply within 100 ms of the announcement while the listener is up.

**Constraints**:
- No key and no value in logs, spans or metric labels (SC-005).
- Payload limit: 8,000 bytes, Postgres's. One invalidation is about 60 bytes, and batches are split under the limit.
- Lock hold times are O(1), except eviction (R5).

**Scale/Scope**: from ThunderForge's grant cache (hundreds of entries, a 5 s lifetime) up to tens of thousands of entries per cache.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-cache-local` has no database or vendor dependency. The Postgres transport lives in `mbr-feed-postgres` beside the hub it uses. A Redis transport could live in `mbr-cache-redis` later. |
| I. In-memory adapter | PASS | `MemInvalidations` (feature `mem`). |
| II. One line, one file | PASS | README doctest, `llms.md`, `docs/guides/cache-local.md` (with ThunderForge's grant cache as the worked example), CHANGELOG entry. |
| III. Strict Rust | PASS | `#![forbid(unsafe_code)]`; `#[non_exhaustive]` `thiserror` errors; `default = []`; the salt is a `SecretBox<[u8; 32]>` and `Debug` redacts it. |
| IV. Deterministic tests | PASS | A fake clock, an in-process bus and no sleeps. `testkit::invalidations_conformance!` runs against the mem and Postgres transports (R7). |
| V. Observability | PASS | Counters and OpenTelemetry instruments labelled by cache name only. Spans for announce and receive carry `namespace` and `outcome`, never a key or digest. |

**Post-design re-check**: PASS. The one cross-spec dependency is `mbr-feed-postgres` → `mbr-cache-local`, behind the `invalidations` feature, so a feed-only service doesn't pull in the cache.

## Project Structure

### Documentation (this feature)

```text
specs/036-cache-invalidation/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/api.md
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-cache-local/
├── Cargo.toml           # features: mem, otel, testkit; default = []
├── README.md, llms.md
├── src/
│   ├── lib.rs
│   ├── error.rs         # AnnounceError, ConfigError
│   ├── key.rs           # CacheKey (stable bytes), Digest, Salt
│   ├── store.rs         # the bounded map: entries, generations, eviction
│   ├── cache.rs         # LocalCache: get, ticket, fill, get_or_load, forget, clear
│   ├── wire.rs          # Invalidation encode/decode, batching under the payload limit
│   ├── port.rs          # Invalidations trait, Received::{Forget, Gap}
│   ├── attach.rs        # attach(cache, transport): the receive task
│   ├── metrics.rs
│   ├── mem.rs           # feature mem: MemInvalidations
│   └── testkit.rs       # feature testkit: invalidations_conformance!
└── tests/
    ├── guard.rs         # every ordering of ticket/forget/clear/fill (US2, SC-002)
    ├── bounds.rs        # expiry, size bound, eviction order (US3)
    ├── replicas.rs      # two caches on the mem bus; gaps; bad payloads (US1, US4)
    └── no_keys.rs       # captured spans and metrics carry no key (SC-005)

crates/mbr-feed-postgres/src/invalidations.rs   # feature invalidations: PgInvalidations
crates/mbr-feed-postgres/tests/invalidations.rs # conformance + two hubs + killed listener

docs/guides/cache-local.md
```

**Structure Decision**: this is a new crate, not part of `mbr-cache-redis`. That crate is a shared remote cache with its own `Cache` trait, async and fallible on every call; this one is a synchronous local map whose hits can't fail. The name says where the values live.

## Complexity Tracking

No violations.

Judgement call: the Postgres transport goes in `mbr-feed-postgres`, not in a `mbr-cache-local-postgres` crate. It is about 80 lines and needs the hub, which lives there. A separate crate would only re-export it.
