# Tasks: Events, NATS JetStream and Transactional Outbox

**Input**: Design documents from `/specs/008-events/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/; features 001 (workspace, `llms.md`), 002 (`mbr-config` env/`_FILE`/clap), 003 (`mbr-testkit` `Clock`/`FakeClock`, `mbr-health` `HealthCheck`/`Readiness`), 007 (`mbr-store-postgres`) merged.

**Tests**: Requested by the spec (TDD: conformance suites written before adapters; `#[sqlx::test]` for outbox SQL; NATS integration behind `integration` + `#[ignore]`).

## Format: `[ID] [P?] [Story] Description`

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Add workspace members `crates/mbr-events-core`, `crates/mbr-events-nats`, `crates/mbr-events-outbox`, `crates/mbr-events-testkit` to root `Cargo.toml`; add `[workspace.dependencies]` entries `async-nats = "0.50"`, `arc-swap`, `tokio-util`, `futures`, `uuid` (`v7`, `serde`), `chrono` (`serde`), `secrecy`, `humantime`, `bytes`, `testcontainers`, `nkeys`; add `openssl` to `deny.toml` bans if not already present (001)
- [x] T002 [P] Create `crates/mbr-events-core/Cargo.toml` (workspace-inherited fields, `lints.workspace = true`, features `default = []`, `mem = ["dep:tokio/sync"]`; deps serde, serde_json, thiserror, futures, tokio (sync, time), tokio-util, tracing, uuid, chrono, bytes, mbr-testkit (Clock), mbr-health (Readiness)) and `src/lib.rs` with `#![forbid(unsafe_code)]`, crate docs and empty module list
- [x] T003 [P] Create `crates/mbr-events-nats/Cargo.toml` (features `default = []`, `clap`, `mem` → `mbr-events-core/mem`; deps async-nats, arc-swap, secrecy, mbr-config, mbr-health, mbr-testkit, tracing, tokio, futures, serde_json) and `src/lib.rs`
- [x] T004 [P] Create `crates/mbr-events-outbox/Cargo.toml` (features `default = []`; deps mbr-events-core, mbr-store-postgres, sqlx 0.9 via re-export, mbr-health, mbr-testkit, tokio, tokio-util, tracing), `build.rs` with `mbr_store_postgres::migrations_build_script!()`, empty `migrations/` and `src/lib.rs`
- [x] T005 [P] Create `crates/mbr-events-testkit/Cargo.toml` (features `default = []`, `integration = ["dep:testcontainers", "dep:nkeys", "dep:mbr-events-nats"]`; deps mbr-events-core (`mem`), mbr-testkit, tokio, futures, serde, serde_json, tracing, tracing-subscriber) and `src/lib.rs`
- [x] T006 `cargo build --workspace` succeeds with the four empty crates; `make lint` green

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Core types and the conformance suites every story builds on.

- [x] T007 [P] Implement `crates/mbr-events-core/src/error.rs` (`EventsError` per data-model, `BoxError`, `Result<T>`, `HandlerError`) with unit tests for `Display` strings
- [x] T008 [P] Implement `crates/mbr-events-core/src/subject.rs` (`validate_subject`, `validate_filter`, `matches` with `*`/`>`, `dead_letter_subject`) with table-driven unit tests (`orders.*` vs `orders.placed`, `orders.>` vs `orders.a.b`, `*` not matching empty token)
- [x] T009 [P] Implement `crates/mbr-events-core/src/backoff.rs` (`Backoff`, `DEFAULT_BACKOFF`, `delay(attempt)` clamping, `FromStr` for `1s,5s,30m`, empty table → `Config`) with unit tests
- [x] T010 Implement `crates/mbr-events-core/src/event.rs` (`Event` trait, `Envelope<T>`, `RawEnvelope`, `Codec::Json`, UUID v7 from `Clock`, `encode`/`decode`) with serde round-trip and snapshot test against `contracts/envelope.md` JSON (depends on T007, T008)
- [x] T011 Implement `crates/mbr-events-core/src/delivery.rs` (`Delivery<T>`, `AckHandle` over a `dyn Acker` with double-ack guard, `Outcome`, `HandlerContext`, `Handler` trait + closure blanket impl, `HeaderMap` with constants `NATS_MSG_ID`, `TRACEPARENT`, `MBR_*`) (depends on T010)
- [x] T012 Implement `crates/mbr-events-core/src/ports.rs` (`Publisher`, `Subscriber`, `Receipt`, `SubscribeSpec`) and `src/dyn_bus.rs` (`DynPublisher`, `DynBus`, `RawDelivery`, blanket impls, typed facade on `Arc<dyn DynBus>`) (depends on T011)
- [x] T013 Create `crates/mbr-events-testkit/src/events.rs` (`Ping`, `OrderPlaced`, `VersionedV2`), `src/scripted.rs` (`ScriptedHandler`, `Step`), `src/replay.rs` (`ReplayLog`), `src/lib.rs` re-exports and `tracing_capture()` (depends on T012)
- [x] T014 Write `crates/mbr-events-testkit/src/publisher_suite.rs` and `src/subscriber_suite.rs` implementing every case in `contracts/testkit.md` against the `Publisher`/`Subscriber` ports (compiles; no adapter yet) (depends on T013)
- [x] T015 Write `crates/mbr-events-testkit/src/consumer_loop_suite.rs` with the scripted scenarios and exact ack sequences from `contracts/consumer-loop.md` (against a `ConsumerLoop` API stub declared in core; fails to link until Phase 4) (depends on T014)

**Checkpoint**: core types compile, suites compile against the ports; no adapter passes yet.

## Phase 3: User Story 2 - Typed publish through a swappable bus (Priority: P1) 🎯 MVP part 1

**Goal**: `Event`/`Envelope` contract, `Memory` bus in core, `NatsBus` publish/subscribe with `Nats-Msg-Id` and `PubAck`.

**Independent Test**: `publisher_suite` and `subscriber_suite` pass against `Memory` offline and against NATS (testcontainer, `integration`).

### Tests for User Story 2

- [x] T016 [US2] Write `crates/mbr-events-testkit/tests/memory.rs` invoking `publisher_suite` and `subscriber_suite` on `Memory::new(FakeClock)`; confirm it fails (no `Memory` yet)
- [x] T017 [P] [US2] Write `crates/mbr-events-nats/tests/conformance.rs` (`#[ignore]`, `cfg(feature = "integration")`) invoking `publisher_suite`/`subscriber_suite` on `NatsBus` from `containers::nats()` with an `ensure_stream("TESTKIT", ["testkit.>"])`; confirm it fails to compile/run

### Implementation for User Story 2

- [x] T018 [US2] Implement `crates/mbr-events-core/src/mem/mod.rs` and `src/mem/redelivery.rs` (`Memory`: publish recording, dedupe window on `Nats-Msg-Id`, `set_failing`/`fail_next`, subscribe streams with filter matching, per-durable cursor, `replay_from_start`, `redeliver_due`/`redeliver_all`, `max_deliver`, `acks()`, `drain`, `clear`) until T016 passes
- [x] T019 [P] [US2] Implement `crates/mbr-events-testkit/src/containers.rs` (`nats()`, `NatsContainer { config(), stop(), start(), with_auth(..) }`, pinned image, `MBR_TEST_NATS_IMAGE` override) behind `integration`
- [x] T020 [P] [US2] Implement `crates/mbr-events-nats/src/credentials.rs` (`CredentialSpec`, `apply(ConnectOptions) -> ConnectOptions`, redacting `Debug`) and `src/config.rs` (`NatsConfig` + `from_lookup` per `contracts/nats-config.md`, URL userinfo rejection, conflicting-family error, TLS fields, `danger_plaintext`, `Deserialize`) with unit tests on a `HashMap` `Lookup`
- [x] T021 [US2] Implement `crates/mbr-events-nats/src/connection.rs` (`ConnectionManager::connect`: `ConnectOptions` with `require_tls` unless `danger_plaintext`, CA/mTLS, `retry_on_initial_connect`, `reconnect_delay_callback` capped 4 s, `event_callback` → `watch<ConnState>`, `ArcSwap<Client>`, `jetstream()`, `drain(timeout)`) and `src/error.rs` (async-nats → `EventsError`) (depends on T020)
- [x] T022 [US2] Implement `crates/mbr-events-nats/src/headers.rs` (header constants, `inject_trace`/`extract_trace` via `tracing_opentelemetry` context, `HeaderMap` ↔ `async_nats::HeaderMap`) and `src/bus.rs` `Publisher` impl for `NatsBus` (`Nats-Msg-Id`, `PubAck` await with `request_timeout`, `duplicate` flag, span `events.publish`) (depends on T021)
- [x] T023 [US2] Implement `crates/mbr-events-nats/src/consumer.rs` (durable pull consumer get-or-create with `max_deliver`, `ack_wait`, `filter_subjects`, JetStream `backoff`; `fetch` loop with `expires`; `ConsumerNotFound`/`StreamNotFound` → recreate; `Delivery` stream with JetStream-backed `AckHandle`; `Subscriber` impl on `NatsBus`) until T017 passes (depends on T022)
- [x] T024 [US2] Implement `crates/mbr-events-nats/src/stream.rs` (`StreamSpec`, `ensure_stream` union-widening and drift policy from research R5, dead-letter coverage check) with an `integration` test in `tests/conformance.rs` for create-then-widen-then-conflict (depends on T021)
- [x] T025 [US2] Implement `Bus` enum in `crates/mbr-events-nats/src/bus.rs` (`from_env(clock)`, inline fallback rule from research R11 with one `warn!`, `into_dyn()`, delegation impls) with unit tests for the fallback decision table

**Checkpoint**: `cargo test -p mbr-events-testkit` passes offline; `cargo test -p mbr-events-nats --features integration -- --ignored` passes publish/subscribe suites.

## Phase 4: User Story 1 - Durable JetStream consumer in one call (Priority: P1) 🎯 MVP part 2

**Goal**: `ConsumerSpec` + `ConsumerLoop` in core with the full ack/nak/term/dead-letter/drain semantics, running on `Memory` and `NatsBus`.

**Independent Test**: `consumer_loop_suite` passes against `Memory` offline and against NATS behind `integration`; both record identical ack sequences.

### Tests for User Story 1

- [x] T026 [US1] Add `consumer_loop_suite` invocation to `crates/mbr-events-testkit/tests/memory.rs`; confirm it fails (no loop)
- [x] T027 [P] [US1] Add `consumer_loop_suite` invocation to `crates/mbr-events-nats/tests/conformance.rs` with `ack_wait = 500ms` and the NATS `Redeliver`/`AckRecorder` helpers in `crates/mbr-events-nats/src/testkit_support.rs` (feature `integration`)
- [x] T028 [P] [US1] Write unit tests `crates/mbr-events-core/src/consumer/decide.rs` for the decision table in `contracts/consumer-loop.md` (every row × attempt boundary × `dead_letter` on/off)

### Implementation for User Story 1

- [x] T029 [US1] Implement `crates/mbr-events-core/src/consumer/mod.rs` `ConsumerSpec` (defaults per data-model, typestate builder with required `stream`/`durable`, `from_env`/`from_env_prefixed` overlay via `mbr_config::Lookup`, `subscribe_spec()`) with unit tests on env overlay
- [x] T030 [US1] Implement `crates/mbr-events-core/src/consumer/decide.rs` (pure `decide()`) until T028 passes
- [x] T031 [US1] Implement `crates/mbr-events-core/src/consumer/dead_letter.rs` (dead-letter `RawEnvelope` + headers `Mbr-Error`, `Mbr-Error-Detail` (truncated, no payload), `Mbr-Attempts`, `Mbr-Original-Subject`, `Mbr-Dead-Lettered-At`, `Nats-Msg-Id = <id>.dead.<n>`) with a unit test against `contracts/envelope.md`
- [x] T032 [US1] Implement `ConsumerLoop` builder and `run` in `crates/mbr-events-core/src/consumer/mod.rs` (subscribe, resubscribe on `Unavailable` with `[1s,2s,4s]` backoff, bounded concurrency via `Semaphore`, per-message `tokio::spawn` with `JoinError::is_panic` → `panic` decision, `progress()` ticker at `ack_wait/2`, span `events.consume` with messaging attributes parented from `traceparent`, tracing metric fields, `Readiness` flag + `last_cycle`, drain on shutdown with `drain_timeout`) until T026 passes
- [x] T033 [US1] Re-export `ConsumerLoop`/`ConsumerSpec` from `crates/mbr-events-nats/src/lib.rs`, add `NatsBus::consumer_loop(spec)` convenience, and make T027 pass (fix any JetStream-specific ack timing issues; consumer `backoff` must equal `spec.backoff`)
- [x] T034 [US1] Add `crates/mbr-events-nats/tests/reconnect.rs` (`integration`): stop container mid-consume → loop recreates consumer and `HealthCheck` flips `Down("nats: reconnecting")` → start → `Up`, no lost envelope (SC-003 consumer half)

**Checkpoint (MVP)**: core + NatsBus + ConsumerLoop + testkit; slam/gh-audit workers can be ported.

## Phase 5: User Story 4 - Credentials, reconnect and readiness (Priority: P2)

**Goal**: Every `CredentialSpec` variant connects; `clap` `NatsArgs`; `HealthCheck` wiring in the example service.

**Independent Test**: `tests/credentials.rs` connects with creds file, nkey, token, user/pass (plain and `_FILE`) against auth-enabled containers; `tests/reconnect.rs` from T034 covers state flips.

- [x] T035 [US4] Write `crates/mbr-events-nats/tests/credentials.rs` (`integration`, `#[ignore]`): one test per `CredentialSpec` variant using `NatsContainer::with_auth(..)`, plus `plaintext_refused_without_danger_flag`; confirm failures
- [x] T036 [US4] Implement `NatsArgs` in `crates/mbr-events-nats/src/config.rs` behind feature `clap` (flags per `contracts/nats-config.md`, `hide_env_values`, `help_heading = "NATS"`, `into_config()`) with a `clap` parse unit test
- [x] T037 [US4] Implement `HealthCheck` for `ConnectionManager` in `crates/mbr-events-nats/src/connection.rs` (`name = "nats"`, `Up` only when `Connected`, optional 2 s `flush` probe) and pass `mbr_health::testkit::assert_check_contract`
- [x] T038 [US4] Make T035 pass (nkey via `ConnectOptions::nkey`, creds via `credentials_file`, token, user/pass; `_FILE` paths through `mbr_config::env::secret`)
- [x] T039 [US4] Wire `apps/example-service/src/main.rs`: `NatsArgs` flattened, `Bus::from_env`, `ensure_stream`, `health.hard("nats", conn)`, `drain` in shutdown sequence; `apps/example-service/src/events.rs` with `OrderPlaced`, a `POST /orders` publish handler and the mailer `ConsumerLoop` task registered soft in `Readiness`

**Checkpoint**: `/readyz` in the example service reports NATS (SC-006).

## Phase 6: User Story 3 - Transactional outbox (Priority: P2)

**Goal**: `Outbox::enqueue` in the caller's transaction; `relay_once`/`spawn_relay` with `SKIP LOCKED`; `OutboxHealth`.

**Independent Test**: `outbox_suite` over `PgStore` (`#[sqlx::test(migrator = "MIGRATOR")]`) + `Memory` bus: failing bus leaves rows pending; after `set_failing(false)` and one `relay_once` all rows are sent and the bus holds each envelope exactly once.

- [x] T040 [US3] Write `crates/mbr-events-testkit/src/outbox_suite.rs` (`OutboxDriver` trait + cases from `contracts/testkit.md`) and `crates/mbr-events-outbox/tests/outbox.rs` (`#[sqlx::test(migrator = "MIGRATOR")]`, `Memory` bus, `FakeClock`) invoking it; confirm failure
- [x] T041 [US3] Write `crates/mbr-events-outbox/migrations/0001_mbr_outbox.sql` per `contracts/outbox.md` and `static MIGRATOR` in `src/lib.rs`
- [x] T042 [P] [US3] Implement `crates/mbr-events-outbox/src/row.rs` (`OutboxRow` `FromRow`, `OutboxState`, payload-eliding `Debug`)
- [x] T043 [US3] Implement `crates/mbr-events-outbox/src/enqueue.rs` (`Outbox::enqueue`, `enqueue_raw`, missing-table error naming the migration, `purge_sent_before`) (depends on T041, T042)
- [x] T044 [US3] Implement `crates/mbr-events-outbox/src/relay.rs` (`RelayConfig` + `from_env`, `relay_once` with the claim/publish/update transaction and `publish_timeout`, `RelayReport`, `spawn_relay` with `Notify` waker + interval + `CancellationToken`, span `outbox.relay` and metric fields, never logging payload) until T040 passes (depends on T043)
- [x] T045 [US3] Implement `crates/mbr-events-outbox/src/health.rs` (`OutboxHealth` `HealthCheck`, degraded over `backlog_threshold`) and pass `assert_check_contract`
- [x] T046 [US3] Add `crates/mbr-events-nats/tests/reconnect.rs` case `relay_survives_nats_restart` (`integration`): relay against a restarted container, assert each id appears once in the stream (SC-003 relay half)
- [x] T047 [US3] Wire the outbox into `apps/example-service` (`enqueue` in the `POST /orders` transaction, `spawn_relay`, `health.soft("outbox", ..)`, `RelayWaker::wake()` after commit)

**Checkpoint**: outbox suite green offline (Postgres via `#[sqlx::test]`), relay restart test green under `integration`.

## Phase 7: User Story 5 - KV leases and switches (Priority: P3)

**Goal**: `Lease` and `Switches` on JetStream KV with `mem` equivalents.

**Independent Test**: `tests/kv.rs` (`integration`): two contenders, exactly one holds; release/expiry lets the other acquire; `Switches::watch` observes a change.

- [x] T048 [US5] Write `crates/mbr-events-nats/src/kv/mod.rs` `Kv` trait and `MemoryKv` (feature `mem`, revision counters, injected `Clock`) plus unit tests for `Lease`/`Switches` on `MemoryKv` with `FakeClock` (acquire, contend, renew, expire, release; watch yields change); confirm failure
- [x] T049 [P] [US5] Write `crates/mbr-events-nats/tests/kv.rs` (`integration`, `#[ignore]`) with the two-process contention and watch scenarios
- [x] T050 [US5] Implement `crates/mbr-events-nats/src/kv/lease.rs` (`acquire` via `create` → on exists read + expired → CAS `update`; `renew`; `release` with revision; stored `{holder, expires_at}`; `ensure_kv(bucket, max_age = 2*ttl)`) until T048 lease cases pass
- [x] T051 [US5] Implement `crates/mbr-events-nats/src/kv/switches.rs` (`load`, `watch` task → `watch::Receiver<BTreeMap<String,bool>>`, `is_enabled`, value parsing, `set`) until T048 switch cases pass
- [x] T052 [US5] Implement `JetStreamKv` in `crates/mbr-events-nats/src/kv/mod.rs` until T049 passes

**Checkpoint**: all five stories independently green.

## Phase 8: Polish & Cross-Cutting Concerns

- [x] T053 [P] Write `crates/mbr-events-core/README.md` + `lib.rs` doc header with a compiling doctest (Memory bus publish + ConsumerLoop on `Memory`), `crates/mbr-events-nats/README.md` + doctest (`no_run`: `Bus::from_env` + loop), `crates/mbr-events-outbox/README.md` + doctest (`no_run`), `crates/mbr-events-testkit/README.md`
- [x] T054 [P] Write `docs/guides/events.md` (adoption guide: envelope contract, stream ownership, consumer migration from slam/gh-audit copies with before/after, outbox adoption, credential setup, TLS/`danger_plaintext`, dedupe window caveat)
- [x] T055 [P] Add `CHANGELOG.md` entry under Unreleased for the four crates
- [x] T056 Audit: `grep -rn "unwrap()\|expect(" crates/mbr-events-*/src` shows only `#[cfg(test)]` hits; `grep -rn "payload" crates/mbr-events-*/src | grep tracing` shows none; `Debug` of `NatsConfig`/`CredentialSpec`/`OutboxRow` tested for redaction
- [x] T057 Add CI job `integration` to `.github/workflows/ci.yml` and `templates/ci.yml` (`cargo test --workspace --features integration -- --ignored`, Docker service available, `continue-on-error: false`), per `specs/001-workspace-foundation/contracts/ci-jobs.md`
- [x] T058 Run `make check` (fmt, clippy `-D warnings`, test, deny, doc) and `cargo test --workspace --features integration -- --ignored` locally; fix findings
- [x] T059 Write `crates/mbr-events-core/llms.md`, `crates/mbr-events-nats/llms.md`, `crates/mbr-events-outbox/llms.md`, `crates/mbr-events-testkit/llms.md` (six sections per `specs/001-workspace-foundation/contracts/llms-fragment.md`; every cargo feature mentioned; env tables copied from `contracts/nats-config.md`)
- [x] T060 Run `make llms` and commit regenerated `llms.txt` / `llms-full.txt`; `make llms-check` passes
- [x] T061 Validate `quickstart.md` end to end against the example service with a local `nats-server -js` (TLS via a self-signed cert, no `danger_plaintext`) and record the result in the PR description

## Dependencies & Execution Order

### Phase Dependencies

- Phase 1 → Phase 2 → Phase 3 (US2) → Phase 4 (US1) → {Phase 5 (US4) ∥ Phase 6 (US3) ∥ Phase 7 (US5)} → Phase 8.
- US1 depends on US2 (the loop consumes `Delivery` streams from the ports); both are P1 and together form the MVP.
- US3 depends on US2 (`DynPublisher`) and on feature 007 being merged; US4 and US5 depend on the `ConnectionManager` from T021.

### Within Each User Story

- Suites/tests first and failing (T016/T017, T026–T028, T035, T040, T048/T049) before implementation.
- Core types (Phase 2) → Memory → NATS; `decide()` → dead-letter → loop; migration → row → enqueue → relay → health.
- T019 (container helper) gates every `integration` test; T021 gates T022–T024, T034–T038, T050–T052.

### Parallel Opportunities

- T002–T005; T007–T009; T017/T019/T020 alongside T018; T027/T028 alongside T026; T042 alongside T041; T049 alongside T048; T053–T055.

## Parallel Example: User Story 2

```bash
Task: "Implement Memory bus in crates/mbr-events-core/src/mem/ until tests/memory.rs passes"           # T018
Task: "Implement containers::nats() in crates/mbr-events-testkit/src/containers.rs"                    # T019
Task: "Implement CredentialSpec + NatsConfig in crates/mbr-events-nats/src/{credentials,config}.rs"    # T020
```

## Implementation Strategy

- **MVP** = Phases 1–4: `mbr-events-core` (types, Memory, ConsumerLoop), `mbr-events-nats` (connection, publish, durable consumer, streams, `Bus::from_env`), `mbr-events-testkit` (all three suites + container). Stop, run both suites, port one slam worker as the proof (SC-001).
- **Increment 2** = Phase 5 (credentials/health/example wiring) and Phase 6 (outbox), either order; Phase 7 last.
- Commit after each task or checkpoint; one signed commit per task group via the `gitops` MCP server.
