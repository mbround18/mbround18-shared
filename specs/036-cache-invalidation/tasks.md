---
description: "Tasks for 036: mbr-cache-local, cache entries forgotten across every replica"
---

# Tasks: mbr-cache-local (036)

**Input**: Design documents from `specs/036-cache-invalidation/`: plan.md, spec.md, research.md (R1–R8), data-model.md, contracts/api.md, quickstart.md.

**Tests**: These are required, as in 035: write each test first and watch it fail.

**Conventions**: the same as 035's tasks. The crate is `crates/mbr-cache-local`.
- Clock-driven tests use `mbr_testkit::FakeClock`.
- The Postgres transport is in `crates/mbr-feed-postgres`, behind feature `invalidations`, and needs 035's T020.

## Phase 1: Setup

- [X] T001 Create `crates/mbr-cache-local/` with:
  - `Cargo.toml`, `src/lib.rs` (`#![forbid(unsafe_code)]` and the crate doc header), and stubs for `README.md` and `llms.md`.
  - Features: `default = []`, `mem`, `testkit` (implies `mem`), `otel`, `uuid`.
  - Dependencies: `blake3`, `mbr-testkit`, `secrecy`, `tokio` (`sync`, `rt`, `macros`), `thiserror`, `tracing`, and optionally `uuid`.
  - Add it to the root `[workspace.dependencies]`.
  - No new crates.io dependency: check with `make deps-check deny`.
- [X] T002 In `crates/mbr-feed-postgres/Cargo.toml`, add feature `invalidations = ["dep:mbr-cache-local"]`.

## Phase 2: Foundational

- [X] T003 [P] Write `crates/mbr-cache-local/src/error.rs`:
  - `AnnounceError { Transport(String), TooLarge }`;
  - `ConfigError { Name, Ttl, MaxEntries, NoSalt, Salt }`;
  - both `#[non_exhaustive]`, with no key or digest in any message.
- [X] T004 [P] Write `crates/mbr-cache-local/src/key.rs`:
  - the `CacheKey` trait, with impls for `str`, `String`, `[u8]`, `Vec<u8>`, `[u8; N]`, `u64`, `i64` and `(A, B)`, plus `Uuid` under feature `uuid`. Tuples are length-prefixed so `("ab","c") != ("a","bc")`.
  - `Salt` (`SecretBox<[u8; 32]>`): `from_bytes`, `from_env` (base64), `from_file`. `Debug` is redacted.
  - `Digest([u8; 16])`: the keyed BLAKE3 hash, truncated (R3).

  Add unit tests: stable digests, salt-dependent digests, tuple separation, redacted `Debug`.
- [X] T005 [P] Write `crates/mbr-cache-local/src/wire.rs`:
  - `encode(namespace, &[Digest]) -> Vec<String>`, split under 8,000 bytes;
  - `decode(&str) -> Result<(namespace, Vec<Digest>), Bad>`, strict per data-model: `v1`, a known namespace, 32 lowercase hex characters per digest, at most 190 digests.

  Add unit tests, including fuzz-style inputs: empty, uppercase, an extra colon, a very large payload.

**Checkpoint**: the crate builds with no features and with all features.

## Phase 3: User Story 2 - A stale read can't come back (P1) 🎯 MVP

The guard is built first because every other story stores through it.

**Goal**: a fill whose ticket came before a forget or clear of its key is refused.

**Independent test**: `cargo test -p mbr-cache-local --test guard` passes.

- [X] T006 [P] [US2] Write failing tests in `crates/mbr-cache-local/tests/guard.rs`:
  - ticket, forget, fill: refused;
  - forget, ticket, fill: stored;
  - ticket, clear, fill: refused;
  - ticket, forget of another key, fill: stored;
  - an exhaustive check over every order of {ticket A, forget A, clear, fill A}: a value is stored only when nothing that ends A came after its ticket (SC-002);
  - a ticket older than `max_load_time` is refused;
  - the forget record is pruned after `max_load_time`;
  - `get_or_load` stores the value when nothing intervened and refuses it when a forget lands during the load, and the loader's error is passed through.
- [X] T007 [US2] Implement (folded into `cache.rs`) `crates/mbr-cache-local/src/store.rs`: entries keyed by digest, `generation`, `forgotten` and `cleared_at`, behind one `std::sync::Mutex` (data-model; R2).
- [X] T008 [US2] Implement `crates/mbr-cache-local/src/cache.rs`:
  - `LocalCache::builder(name)`, with `ttl`, `max_entries`, `max_load_time`, `salt` and `clock`, and `build() -> Result<Arc<Self>, ConfigError>`.
  - `get`, `ticket` (not `Clone`), `fill -> Filled`, `get_or_load`, `clear`.
  - `forget` and `forget_many`: local only for now.

  Make T006 pass.

**Checkpoint**: commit "feat(cache-local): the ticket guard (036 US2)".

## Phase 4: User Story 3 - Small and cheap (P2)

**Goal**: lifetimes, a size bound and counters.

**Independent test**: `cargo test -p mbr-cache-local --test bounds` passes.

- [X] T009 [P] [US3] Write failing tests in `crates/mbr-cache-local/tests/bounds.rs`:
  - an entry stored at T misses at T + ttl and hits just before;
  - the cache never exceeds `max_entries` over 10,000 random fills;
  - at the bound, expired entries are swept before any live one is evicted, and then the oldest goes first;
  - the counters (`hits`, `misses`, `evictions`, `refused_fills`, `clears`) match a scripted run.
- [X] T010 [US3] Add eviction to `store.rs` (R5): a `BTreeMap<(Instant, seq), Digest>`, swept on insert.
- [X] T011 [US3] Implement `crates/mbr-cache-local/src/metrics.rs`: `CacheMetrics` atomics for `hits`, `misses`, `forgets_local`, `forgets_remote`, `refused_fills`, `clears`, `evictions` and `bad_payloads`.
  - Under `otel`, the `mbr_cache.*` instruments labelled `cache=<name>`.
  - Test them with the in-memory exporter.

**Checkpoint**: commit "feat(cache-local): lifetimes, bound and metrics (036 US3)".

## Phase 5: User Story 1 - Ending something stops it everywhere (P1)

**Goal**: forgets are announced and applied by every replica, and a gap clears the cache.

**Independent test**: `cargo test -p mbr-cache-local --features mem --test replicas` passes.

- [X] T012 [P] [US1] Write `crates/mbr-cache-local/src/port.rs`: the `Invalidations` trait (`announce`, `subscribe`) and `Received::{Forget { namespace, digests }, Gap}`.
- [X] T013 [P] [US1] Write `crates/mbr-cache-local/src/mem.rs` (feature `mem`):
  - `MemInvalidations::bus()`, which gives connected handles, and `::pair()`;
  - `drop_next()` and `gap()` for tests;
  - a node receives its own announcements, as Postgres delivers them.
- [X] T014 [P] [US1] Write failing tests in `crates/mbr-cache-local/tests/replicas.rs`:
  - two caches on one bus both cache K, one forgets, and the other misses after the receive task runs;
  - a remote forget refuses an outstanding ticket (spec US2-3);
  - `gap()` clears both caches and refuses outstanding tickets;
  - a dropped message is bounded by the lifetime;
  - a bad payload and an unknown namespace are counted in `bad_payloads` and change nothing;
  - a node's own echo is harmless;
  - with the announce failing, `forget` returns `AnnounceError` and the entry is still gone locally;
  - a cache with no transport still forgets locally;
  - `attach` without a salt returns `ConfigError::NoSalt`;
  - `forget_many` of 500 keys produces 3 payloads.
- [X] T015 [US1] Implement `crates/mbr-cache-local/src/attach.rs`:
  - `attach(&cache, transport) -> Result<AttachHandle, ConfigError>`, which spawns the receive task (R4).
  - A `Lagged` error counts as a gap.
  - `forget` and `forget_many` now announce after the local forget.
  - Spans `cache.announce` and `cache.receive`.

  Make T014 pass.

**Checkpoint**: commit "feat(cache-local): cross-replica forgets on the mem bus (036 US1)".

## Phase 6: User Story 4 - Choose how invalidations travel (P3)

**Goal**: the Postgres transport on 035's hub, proven by the same conformance suite.

**Independent test**: `cargo test -p mbr-feed-postgres --features invalidations,integration --test invalidations` passes.

- [X] T016 [P] [US4] Write `crates/mbr-cache-local/src/testkit.rs`: `invalidations_conformance!(make_pair)` (R7). Run it against `MemInvalidations` in `crates/mbr-cache-local/tests/conformance.rs`.
- [X] T017 [P] [US4] Write failing integration tests in `crates/mbr-feed-postgres/tests/invalidations.rs`:
  - the conformance suite on two hubs and one database;
  - a forget on one is applied by the other within 100 ms (SC-001);
  - `pg_terminate_backend` on a hub clears its caches;
  - with the pool closed, `forget` errors and still forgets locally;
  - two caches in one process share one listener connection (`pg_stat_activity`).
- [X] T018 [US4] Implement `crates/mbr-feed-postgres/src/invalidations.rs` (R8):
  - `PgInvalidations::new(pool, &hub)`;
  - announce with `SELECT pg_notify($1, $2)`;
  - subscribe through `hub.subscribe("mbr_cache_<namespace>")`, mapping `Notice::Payload` to decoded `Received::Forget` and `Notice::Gap` to `Received::Gap`.

  Make T017 pass.

**Checkpoint**: commit "feat(feed-postgres): Postgres invalidations for mbr-cache-local (036 US4)".

## Phase 7: Polish

- [X] T019 Write `crates/mbr-cache-local/tests/no_keys.rs` (SC-005): with `capture_spans` and the otel in-memory exporter, a run through every operation with a marker key shows neither the key nor its digest anywhere.
- [X] T020 [P] Write the README with a wiring doctest (`get_or_load` plus a forget on the mem bus) and `llms.md`, then run `make llms`.
- [X] T021 [P] Write `docs/guides/cache-local.md` covering:
  - when to use it rather than `mbr-cache-redis`;
  - the ticket guard, and why `get_or_load` is the default;
  - salt setup across replicas;
  - what a gap does;
  - ThunderForge's grant cache as the worked example (a revoke path calling `forget`).

  Add a README table row and a CHANGELOG entry under Unreleased.
- [ ] T022 Clippy `-D warnings` per feature and with `--all-features --all-targets`; `cargo doc -D warnings`; then the full gate, together with 035's T032. Then run `make clean-house`.
- [ ] T023 After release, tell ThunderForge it can replace `TtlCache` and its grant-forget plumbing (SC-004), and that each replica needs the same `MBR_CACHE_<NAME>_SALT`.

## Dependencies

- Setup comes first, then Foundational.
- Then the stories in order: US2 (the guard), US3, US1, US4.
- US1 (T012–T015) needs T008.
- US4 (T016–T018) needs T015 and 035's T020.
- T019–T022 come last.

## Parallel examples

- Phase 2: T003, T004 and T005.
- Phase 5: T012, T013 and T014 together, then T015.
- Phase 6: T016 and T017 together, then T018.

## Implementation strategy

- **MVP:** the guard and the local cache (US2 and US3). It's useful on its own as a safe single-process cache.
- **Next:** the mem bus (US1).
- **Last:** Postgres (US4), once 035's hub has landed.
