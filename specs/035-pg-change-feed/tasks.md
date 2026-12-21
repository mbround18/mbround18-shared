---
description: "Tasks for 035: mbr-feed, a Postgres change feed tailed by cursor and woken by LISTEN/NOTIFY"
---

# Tasks: mbr-feed (035)

**Input**: Design documents from `specs/035-pg-change-feed/`: plan.md, spec.md, research.md (R1–R11), data-model.md, contracts/api.md, quickstart.md.

**Tests**: These are required. The constitution (IV) makes core logic test-first, and every user story has an independent test. Within each story, write the test first and watch it fail.

**Conventions**:
- Paths are relative to the repo root. The crates are `crates/mbr-feed-core` and `crates/mbr-feed-postgres`.
- Test files start with `#![allow(clippy::unwrap_used, clippy::expect_used)]`, and each `[[test]]` in `Cargo.toml` carries `required-features`.
- Core tests use `#[tokio::test(start_paused = true)]`, never real sleeps.
- Postgres tests sit behind feature `integration` and use `mbr_store_testkit::postgres()`.
- Run checks with `CARGO_BUILD_JOBS=4 nice cargo …`.
- Commit (signed, explicit files) at each checkpoint.
- Spec 036 builds on this hub's `Notice` API, so the hub's public surface (T020) must not change shape after its checkpoint.

## Phase 1: Setup

- [X] T001 Create `crates/mbr-feed-core/` with:
  - `Cargo.toml`, `src/lib.rs` (`#![forbid(unsafe_code)]` and the crate doc header), and stubs for `README.md` and `llms.md`.
  - Features: `default = []`, `mem`, `testkit` (implies `mem`), `otel` (dep:opentelemetry with `metrics`).
  - Dependencies: `tokio` (`sync`, `time`, `rt`, `macros`), `thiserror`, `tracing`.
  - Dev-dependencies: `tokio` (`rt-multi-thread`, `macros`, `test-util`), `mbr-testkit`.
- [X] T002 Create `crates/mbr-feed-postgres/` the same way:
  - Features: `default = []`, `otel` (`mbr-feed-core/otel`), `integration`.
  - Dependencies: `mbr-feed-core`, `sqlx` (`postgres`, `runtime-tokio`, `tls-rustls-aws-lc-rs`, `chrono`), `chrono`, `mbr-health`, `tokio`, `thiserror`, `tracing`.
  - Dev-dependencies: `mbr-store-testkit`, `mbr-feed-core` (`testkit`).
  - Add both crates to the root `[workspace.dependencies]`.
  - No new crates.io dependency: check with `make deps-check deny`.

## Phase 2: Foundational

- [X] T003 [P] Write `crates/mbr-feed-core/src/error.rs`, all `thiserror` and `#[non_exhaustive]`:
  - `FeedError { Source(String), Timeout }`;
  - `ConfigError`, one variant per `FeedConfig` field (data-model);
  - messages never carry row contents.
- [X] T004 [P] Write `crates/mbr-feed-core/src/stamp.rs`: `RowStamp { id: i64, at: SystemTime }`, the `Stamped` trait, and `Batch<R> { rows, now }`.
- [X] T005 [P] Write `crates/mbr-feed-core/src/ports.rs`:
  - `EventSource`, with RPITIT `poll(after) -> Batch` and `high_water() -> i64`, `Send`;
  - `EventSink`: `publish(row) -> usize`, and `reap() -> usize` defaulting to 0 (contracts/api.md).
- [X] T006 [P] Write `crates/mbr-feed-core/src/config.rs`: `FeedConfig` with the data-model defaults and these rules, checked by a `validate()` that returns `ConfigError`:
  - name `[a-z0-9_.-]{1,64}`;
  - `poll_interval` > 0;
  - `poll_timeout` ≥ `poll_interval`;
  - `wake_gap` ≤ `poll_interval`;
  - `commit_grace` > 0.

  Add unit tests for each rule.
- [X] T007 Write `crates/mbr-feed-core/src/mem.rs` (feature `mem`): `MemSource<R>`, a scripted source.
  - `push(row)`.
  - `hold(id)` and `release(id)`: a held id is invisible to `poll`, which stages an out-of-order commit.
  - `now(t)`, to set the batch clock.
  - `fail_next(msg)`, `hang_next()` (never resolves) and `panic_next()`.
  - `polls()`, a counter.

  Batches return ascending ids above `after`, capped at the batch size.

**Checkpoint**: both crates build with no features and with all features.

## Phase 3: User Story 1 - Every row, once, in order of discovery (P1) 🎯 MVP

**Goal**: the relay delivers each committed row exactly once, even when commits are out of order. The cursor never passes an unsettled id, and start-up waits for the high-water mark.

**Independent test**: `cargo test -p mbr-feed-core --features mem --test relay --test feed` passes, including the out-of-order scenarios.

- [X] T008 [P] [US1] Write failing tests in `crates/mbr-feed-core/tests/relay.rs` (data-model invariants):
  - ids 1, 3 seen; 2 commits later inside the grace: 2 is delivered once, and the cursor stops below 2 until 2 is settled;
  - a rolled-back id (never appears) doesn't block the cursor once higher rows are older than the grace;
  - repeated batches deliver nothing twice;
  - the cursor never decreases;
  - `sent` holds only ids above the cursor;
  - an exhaustive check over every commit order of 5 ids with a 2-step grace: each delivered exactly once.
- [X] T009 [US1] Implement `crates/mbr-feed-core/src/relay.rs`: `Relay::new(after)`, `absorb(batch, grace) -> Vec<R>`, `cursor()`, `tracked()`, following research R3 and the data-model's three absorb steps. Make T008 pass.
- [X] T010 [P] [US1] Write failing tests in `crates/mbr-feed-core/tests/feed.rs` (US1 part):
  - `Start::AfterNewest` waits while `high_water` fails, retrying every `max(poll_interval, 500 ms)`, and `started` stays false;
  - once it succeeds, only rows above it are delivered;
  - `Start::After(0)` delivers everything;
  - rows reach the sink in id order.
- [X] T011 [US1] Implement `crates/mbr-feed-core/src/feed.rs`:
  - `Feed::builder(name, source, sink)` with the config setters, `.start()` and `.spawn() -> Result<FeedHandle, ConfigError>`.
  - The loop: start (R6), poll, `relay.absorb`, publish each row, `sink.reap()`.
  - `FeedHandle::stop().await` and `metrics()`.

  Make T010 pass.

**Checkpoint**: commit "feat(feed): relay and delivery loop (035 US1)".

## Phase 4: User Story 2 - Woken for latency, polled for correctness (P1)

**Goal**: a wake shortens the wait, storms coalesce, a missed wake costs at most one interval, and one listener serves the process.

**Independent test**: `cargo test -p mbr-feed-core --features mem --test feed wake` and `cargo test -p mbr-feed-postgres --features integration --test wake` pass.

- [X] T012 [P] [US2] Add failing tests to `crates/mbr-feed-core/tests/feed.rs`:
  - with a 1 s interval, `wake()` makes the next poll happen within `wake_gap`;
  - 1,000 wakes inside one gap cause at most 2 polls;
  - a wake during a poll causes one more poll right after it (the `Notify` permit);
  - with no wakes, polls happen every interval;
  - `wake_on(receiver)` turns every notice, including a gap, into a wake.
- [X] T013 [US2] Add the waking to `crates/mbr-feed-core/src/feed.rs` (R7):
  - `select!` over the interval, the `Notify` and stop;
  - the `wake_gap` sleep;
  - `FeedHandle::wake()`;
  - `wake_on<N: Send + 'static>(broadcast::Receiver<N>)`, which spawns a forwarder that ends when the feed stops; a `Lagged` error counts as a wake.
  - Count `wakes`.
- [X] T014 [P] [US2] Write `crates/mbr-feed-postgres/src/error.rs` (`Identifier`, `Connect`, `Listen`, `Query`; `#[non_exhaustive]`), with an identifier validator.
  - Rule: `[a-z_][a-z0-9_]{0,62}`, optionally `schema.` qualified.
  - It returns the quoted form.
  - Add unit tests, including injection attempts.
- [X] T015 [P] [US2] Write `crates/mbr-feed-postgres/src/trigger.rs`.
  - `notify_trigger_sql(table, channel)` returns a statement-level `AFTER INSERT ... FOR EACH STATEMENT` trigger with a function that calls `pg_notify(channel, '')` (R9).
  - `install_notify_trigger(&pool, table, channel)`.
  - Add a unit test on the generated SQL.
- [X] T016 [P] [US2] Write failing integration tests in `crates/mbr-feed-postgres/tests/trigger.rs`:
  - the trigger notifies a plain `PgListener` on insert;
  - a 500-row insert statement notifies once;
  - bad identifiers are refused before any SQL runs.
- [X] T017 [P] [US2] Write failing integration tests in `crates/mbr-feed-postgres/tests/wake.rs`:
  - with a 1 s interval and the hub wired, 95 of 100 rows arrive within 100 ms of commit (SC-002);
  - two subscribers on two channels each get only their own payloads;
  - `pg_terminate_backend` on the hub's backend (found by `application_name = 'mbr-feed-listener'`) gives every subscriber `Notice::Gap`, and the hub reconnects;
  - rows inserted while the listener is down still arrive, by the timer;
  - `pg_stat_activity` shows exactly one listener connection with two channels subscribed.
- [X] T018 [US2] Implement `crates/mbr-feed-postgres/src/hub.rs` (R5):
  - `PgListenerHub::start(&pool)`: a dedicated one-connection pool from the app pool's connect options, with `application_name` `mbr-feed-listener`.
  - `subscribe(channel) -> broadcast::Receiver<Notice>`, which `LISTEN`s on first use.
  - `Notice::{Payload(String), Gap}`. Send `Gap` on first connect and whenever `try_recv` returns `Ok(None)`.
  - Reconnect with backoff from 250 ms doubling to 30 s, logging once per state change.
  - The hub is `Clone`. Dropping the last clone stops the task.

  Make T017 pass.
- [X] T019 [US2] Implement `crates/mbr-feed-postgres/src/source.rs`:
  - `PgSource<T: FromRow + Stamped>::builder(pool, table)`, with `.id_column`, `.stamp_column` and `.batch` (default 500), and validated identifiers.
  - `poll` runs `SELECT t.*, clock_timestamp() AS mbr_feed_now FROM … WHERE id > $1 ORDER BY id LIMIT $2`.
  - `high_water` runs `SELECT coalesce(max(id), 0)`.
  - The docs say that stamp columns must default to `clock_timestamp()` (R4).
- [X] T020 [US2] Re-export the public API from `crates/mbr-feed-postgres/src/lib.rs`, with docs: `PgListenerHub`, `Notice`, `PgSource`, `notify_trigger_sql`, `install_notify_trigger`. This surface is what 036 depends on.

**Checkpoint**: commit "feat(feed-postgres): listener hub, source and trigger (035 US2)".

## Phase 5: User Story 1, against Postgres

- [X] T021 [US1] Write `crates/mbr-feed-postgres/tests/race.rs` (SC-001):
  - Transaction A takes id N and holds. Transaction B takes N+1 and commits. A poll runs. Then A commits.
  - Repeat 100 times with the feed running.
  - Every row is delivered exactly once.
  - Use a table whose `created_at` defaults to `clock_timestamp()`.

**Checkpoint**: commit "test(feed-postgres): out-of-order commits (035 SC-001)".

## Phase 6: User Story 3 - A stalled feed is visible (P2)

**Goal**: hangs, errors and panics are counted and survived, and liveness tells a stalled feed from an idle one.

**Independent test**: `cargo test -p mbr-feed-core --features mem --test feed stall` passes, along with the health tests.

- [X] T022 [P] [US3] Add failing tests to `crates/mbr-feed-core/tests/feed.rs`:
  - `hang_next` gives `timeouts` +1 after `poll_timeout`, then the next poll runs;
  - `fail_next` gives `errors` +1;
  - `panic_next` gives `panics` +1, and the loop keeps running;
  - an idle source keeps `polls` rising with `sent` flat;
  - a hung source keeps `polls` flat until the timeout.
- [X] T023 [US3] Implement `crates/mbr-feed-core/src/metrics.rs` and wire it into the loop.
  - `FeedMetrics` has atomics for `polls`, `sent`, `dropped`, `errors`, `panics`, `timeouts`, `wakes`, `cursor` and `started`.
  - Each poll runs as a spawned task under `tokio::time::timeout`. On timeout, abort the task. A `JoinError::is_panic()` counts as a panic (R2).
  - Add a `feed.poll` span with `feed`, `outcome` and `rows`.
- [X] T024 [P] [US3] Add the OpenTelemetry instruments under feature `otel`: observable counters `mbr_feed.*` and a gauge `mbr_feed.cursor`, labelled `feed=<name>` (contracts/api.md, Telemetry). Test with the `opentelemetry_sdk` in-memory exporter.
- [X] T025 [US3] Implement `crates/mbr-feed-postgres/src/health.rs`:
  - `hub.health()`: degraded while the listener is down.
  - `feed_health(&FeedHandle)`: not ready if `polls` hasn't moved in `3 × max(poll_interval, poll_timeout)`.

  Add tests on a paused clock for both states.

**Checkpoint**: commit "feat(feed): poll isolation, liveness metrics and health (035 US3)".

## Phase 7: User Story 4 - Rows routed to whoever wants them (P3)

**Goal**: per-topic fan-out with lag reporting and reaping.

**Independent test**: `cargo test -p mbr-feed-core --test router` passes.

- [X] T026 [P] [US4] Write failing tests in `crates/mbr-feed-core/tests/router.rs`:
  - two topics, each subscriber gets only its own topic;
  - `publish` returns the receiver count, and 0 for a topic with no subscribers, which the feed counts as `dropped`;
  - a slow subscriber gets `Lagged(n)`;
  - `reap` removes topics with no receivers and returns how many;
  - `RouterSink` drives all of this from a feed.
- [X] T027 [US4] Implement `crates/mbr-feed-core/src/router.rs` (R8): `TopicRouter<K, T>::new(capacity)`, `subscribe`, `publish`, `reap`, `active_topics`, `subscriber_count`, and `RouterSink::new(router, topic_fn)` implementing `EventSink`.

**Checkpoint**: commit "feat(feed): topic router (035 US4)".

## Phase 8: Polish

- [X] T028 [P] Write `crates/mbr-feed-core/src/testkit.rs`: `source_conformance!(make, insert)` (R11). Run it against `MemSource` in `crates/mbr-feed-core/tests/conformance.rs`, and against `PgSource` in `crates/mbr-feed-postgres/tests/source.rs`.
- [ ] T029 [P] Write the READMEs with wiring doctests (constitution II):
  - core: a `MemSource` with a `TopicRouter`;
  - Postgres: hub, source and feed, as `no_run`.

  Write `llms.md` for each crate, then run `make llms`.
- [ ] T030 [P] Write `docs/guides/feed.md` covering:
  - when to use a feed rather than `mbr-events-*`;
  - the table shape, with `clock_timestamp()` and an index on the id;
  - the trigger and the hub;
  - reading the metrics;
  - ThunderForge's `world_events` as the worked example.

  Add README table rows and a CHANGELOG entry under Unreleased.
- [X] T031 A test showing no row contents in logs or spans (FR-014): use `mbr_auth_testkit::capture_spans` with a payload marker on a poll and an error, in `crates/mbr-feed-core/tests/no_values.rs`.
- [ ] T032 Clippy `-D warnings` per feature and with `--all-features --all-targets`; `cargo doc -D warnings`; then the full gate:

  ```sh
  make fmt-check llms-check templates-check lint doc check-features deps-check deny test
  ```

  Then run `make clean-house`.
- [ ] T033 After release, tell ThunderForge it can replace `thunderforge-pg` and `thunderforge-pg-sockets` (SC-005). Note the two departures (R4): "now" comes from the database, and the stamp column must default to `clock_timestamp()`.

## Dependencies

- Setup (T001–T002), then Foundational (T003–T007), then the stories.
- US1 (T008–T011) comes before US2's core part (T012–T013).
- The Postgres part of US2 (T014–T020) needs only Phase 2 and T011.
- T021 needs T011 and T019. US3 needs T011, and T025 also needs T018. US4 (T026–T027) needs only Phase 2.
- Spec 036 needs T020.

## Parallel examples

- Phase 2: T003, T004, T005 and T006 are separate files.
- Phase 4: T014, T015, T016 and T017 can be written together, then T018 and T019.
- US4 can run in parallel with US2 and US3 once T011 is in.

## Implementation strategy

- **MVP:** US1 on the core with the mem source. The relay is where the bugs live.
- **Next:** the Postgres hub and source (US2), then the race test, then liveness (US3) and the router (US4).
- 036 can start once T020 lands.
