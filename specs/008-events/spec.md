# Feature Specification: Events, NATS JetStream and Transactional Outbox

**Feature Branch**: `008-events`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "Typed publish/subscribe core with in-memory bus, async-nats JetStream adapter with the shared consumer loop, stream/KV helpers, credentials and reconnect, Postgres transactional outbox relay, events testkit"

**Research**: `docs/research/02-storage-messaging-patterns.md` §6–§8, §9 (credentials)

## Context

The JetStream pull-consumer loop (create or recreate the durable consumer, fetch a batch, dispatch to a handler, decide ack/nak/term, honour max-deliver and a retry delay, route exhausted messages to a dead-letter subject) is copy-pasted seven times in slam-usa and three times in gh-audit, each copy with its own constants and its own bugs. slam `libs/bus` holds the only `enum Bus { JetStream, Memory }` with a recording memory adapter, the only `ensure_stream_spec` that widens subjects, the only transactional outbox (`outbox.rs`), and KV-backed leases and feature switches; nats-map `crates/natsmap-nats` holds the only `ConnectionManager` with typed `CredentialSpec` and reconnect state. gh-audit alone has an attempt-indexed backoff table and an inline fallback when `NATS_URL` is unset. No repo has a typed envelope, nobody health-checks NATS, and slam is still on async-nats 0.38 while gh-audit and nats-map are on 0.50. The research ranks the consumer loop as the single biggest win across repos. This feature delivers an agnostic events core, one NATS adapter with that loop, an outbox built on `mbr-store-postgres` (feature 007), and a testkit.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Worker author runs a durable JetStream consumer with one call (Priority: P1)

A worker author defines a handler `async fn(Envelope<T>) -> Result<Outcome, HandlerError>`, describes the consumer (`stream`, `durable`, `filter_subjects`, `max_deliver`, `ack_wait`, `backoff`), and calls `ConsumerLoop::run(handler, shutdown)`. The loop creates or recreates the durable, fetches batches, dispatches with tracing spans, acks on success, naks with the attempt-indexed backoff on retryable failure, terms on permanent failure, and publishes to `<subject>.dead` when deliveries are exhausted. It drains cleanly when the shutdown signal fires.

**Why this priority**: Ten copies today, ranked the largest single win in the research; every slam and gh-audit worker collapses onto it.

**Independent Test**: The loop is driven against the in-memory bus with a scripted handler (ack, retry twice then ack, permanent failure) and the recorded ack/nak/term sequence matches; the same test runs against a NATS testcontainer behind `integration`.

**Acceptance Scenarios**:

1. **Given** a handler that returns `Outcome::Ack`, **When** a message is delivered, **Then** the loop acks it and emits span `events.consume` with `messaging.system = "nats"`, `messaging.destination.name`, `messaging.message.id` and `messaging.nats.delivery_attempt`.
2. **Given** a handler that returns `HandlerError::Retry`, **When** the delivery attempt is `n`, **Then** the loop naks with delay `backoff[min(n, backoff.len()) - 1]` (default table `[1s, 5s, 30s, 2m, 10m]`) and the message is redelivered.
3. **Given** a handler that returns `HandlerError::Permanent`, **When** processing fails, **Then** the loop publishes the original payload and an error header to `<subject>.dead` and terms the message so it is never redelivered.
4. **Given** `max_deliver` deliveries have been exhausted, **When** the next delivery arrives, **Then** it is dead-lettered and termed, and a counter `events_dead_lettered_total` increments.
5. **Given** the durable consumer was deleted or the stream reconfigured, **When** fetch fails with a consumer-not-found error, **Then** the loop recreates the consumer and continues without the process restarting.
6. **Given** a shutdown signal, **When** a batch is in flight, **Then** the loop stops fetching, waits up to `drain_timeout` (default 5s) for in-flight handlers, and returns `Ok(())`.

---

### User Story 2 - Service author publishes typed events through a swappable bus (Priority: P1)

A service author depends on `mbr-events-core`, defines `struct OrderPlaced` with `impl Event for OrderPlaced { const SUBJECT: &str = "orders.placed"; }`, and calls `bus.publish(Envelope::new(&clock, OrderPlaced {..}))`. In tests the `Memory` bus records what was published; in production `mbr-events-nats` publishes with a `Nats-Msg-Id` header for de-duplication and awaits the `PubAck`.

**Why this priority**: The core contract everything else in this feature plugs into; needed by US1 and US3.

**Independent Test**: The `publisher_suite` and `subscriber_suite` from `mbr-events-testkit` pass against `Memory` and against NATS (testcontainer).

**Acceptance Scenarios**:

1. **Given** an `Envelope<T>`, **When** serialised, **Then** it carries `id: Uuid` (v7), `subject`, `occurred_at: DateTime<Utc>` from the injected `Clock`, optional `correlation_id`, `payload: T`, and a `schema_version` from `Event::VERSION`.
2. **Given** the same envelope published twice within the stream's duplicate window, **When** the NATS adapter publishes, **Then** both calls send `Nats-Msg-Id = <envelope.id>` and the stream stores one message.
3. **Given** the `Memory` bus, **When** a test asks `published()`, **Then** it returns the envelopes in order, supports `subject_matches("orders.*")` wildcards and `set_failing(true)` to simulate outages.
4. **Given** `Bus` is held as `Arc<dyn DynBus>`, **When** business code publishes, **Then** swapping `Memory` for `Nats` touches only the wiring in `main`.

---

### User Story 3 - Service author writes events in the same transaction as the data (Priority: P2)

A service author inserts a row and an event in one `sqlx` transaction via `Outbox::enqueue(&mut tx, envelope)`; a background relay task publishes pending rows to the bus, marks them sent, and retries with backoff on failure. Publishing is at-least-once; consumers de-duplicate on `Nats-Msg-Id`.

**Why this priority**: slam's `outbox.rs` is the only correct audit-event path in the fleet; it depends on US2 and feature 007.

**Independent Test**: With the `Memory` bus set to failing, enqueued rows remain `pending`; after `set_failing(false)` and one `relay_once`, all rows are `sent` and the bus holds each envelope exactly once.

**Acceptance Scenarios**:

1. **Given** a transaction that enqueues an event and then rolls back, **When** the relay runs, **Then** nothing is published.
2. **Given** 1,000 pending rows, **When** `relay_once` runs, **Then** it claims rows in batches of `batch_size` (default 100) with `FOR UPDATE SKIP LOCKED` (feature 007 `claim_next`), publishes each, and marks `sent_at`; two relay instances never publish the same row twice.
3. **Given** a publish failure, **When** the row's `attempts` increments, **Then** `next_attempt_at` is set from the backoff table and after `max_attempts` the row is marked `failed` and a `tracing` error names the row id, never the payload.
4. **Given** `spawn_relay(bus, store, RelayConfig)`, **When** a transaction commits with new rows, **Then** `RelayWaker::wake()` triggers an immediate pass instead of waiting for the poll interval (default 1s).

---

### User Story 4 - Operator configures credentials and sees NATS in readiness (Priority: P2)

An operator provides credentials as a `.creds` file, an NKey seed, a token, or user/password (plain or `_FILE`), sets `NATS_URL`, and the service connects, reconnects with a capped backoff, exposes NATS state in `/readyz`, and drains on SIGTERM. When `NATS_URL` is unset in development, the service falls back to the in-memory bus with a warning.

**Why this priority**: Required for production deployments; nats-map and slam each solve half of it.

**Independent Test**: Connecting with each `CredentialSpec` variant against the NATS testcontainer succeeds; stopping the container flips `HealthCheck` to unhealthy and restarting it flips it back without a process restart.

**Acceptance Scenarios**:

1. **Given** `NATS_CREDS_FILE`, **When** `NatsConfig::from_env` runs, **Then** `CredentialSpec::Creds(path)` is selected and passed via `ConnectOptions::credentials_file`, never embedded in the URL (async-nats ignores URL credentials).
2. **Given** the server disconnects, **When** reconnect runs, **Then** attempts back off to a 4s cap, the `watch::Receiver<ConnState>` reports `Reconnecting` then `Connected`, and `HealthCheck` reports unhealthy with reason `nats: reconnecting`.
3. **Given** `NATS_URL` is unset and `allow_inline_fallback` is true, **When** `Bus::from_env` runs, **Then** it returns `Bus::Memory` and logs one warning; when false, startup fails with a config error.

---

### User Story 5 - Service author uses JetStream KV for leases and switches (Priority: P3)

A service author acquires a lease (`Lease::acquire(bucket, key, ttl)`) for singleton work and reads runtime feature switches from a KV bucket with a watch, both with in-memory equivalents for tests.

**Why this priority**: Used in slam only; small surface; depends on US4.

**Independent Test**: Two processes contend for one lease against the NATS testcontainer and exactly one holds it; releasing or TTL expiry lets the other acquire.

**Acceptance Scenarios**:

1. **Given** a held lease, **When** the holder calls `renew` before TTL, **Then** it keeps the lease; **When** it stops renewing, **Then** the lease expires after `ttl` and a second acquirer succeeds.
2. **Given** a KV switch bucket, **When** a key changes, **Then** `Switches::watch` yields the new value within one poll and `is_enabled("feature")` reflects it.

---

### Edge Cases

- Handler panics: the loop catches the panic via `catch_unwind` at the task boundary, treats it as `Permanent`, dead-letters, and keeps running.
- Message payload fails to deserialise into `T`: `Permanent`, dead-lettered with header `Mbr-Error = deserialize`; the raw bytes are preserved.
- `ensure_stream` finds an existing stream with fewer subjects: it widens the subject list (union) and never narrows or deletes; a change to storage or retention that cannot be applied in place fails with `EventsError::StreamConflict`.
- Dead-letter subject is not covered by any stream: `ensure_stream` includes `<subject>.dead` for every configured consumer subject in the spec it creates; if an existing stream cannot be widened to cover them, startup validation fails loudly rather than dead-lettering into the void.
- `ack_wait` shorter than handler duration: the loop calls `ack.progress()` (in-progress ack) every `ack_wait / 2` while the handler runs.
- Outbox table missing: `Outbox::enqueue` fails with `StoreError::Other` naming the migration to apply; the outbox migration ships in `mbr-events-outbox/migrations`.
- Relay and consumer share a process: the relay's `Nats-Msg-Id` is the envelope id, so a crash between publish and `sent_at` yields a duplicate the stream rejects within its window.
- Memory bus with no subscriber: publish still records; subscribe later does not replay unless `replay_from_start` is set.
- Clock skew: `occurred_at` comes from the injected `Clock`; consumers must not use it for ordering, only `stream_sequence`.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-events-core` MUST define `trait Event: Serialize + DeserializeOwned + Send + Sync { const SUBJECT: &'static str; const VERSION: u16 = 1; }`, `Envelope<T> { id: Uuid, subject: String, occurred_at: DateTime<Utc>, correlation_id: Option<String>, schema_version: u16, payload: T }` with `Envelope::new(&impl Clock, T)` using UUID v7 ids, and MUST depend on no transport or driver.
- **FR-002**: The core MUST define RPITIT traits `Publisher { async fn publish<T: Event>(&self, Envelope<T>) -> Result<Receipt> }` and `Subscriber { async fn subscribe<T: Event>(&self, SubscribeSpec) -> Result<impl Stream<Item = Delivery<T>>> }`, plus `dyn`-compatible `DynPublisher`/`DynBus` wrappers over serialised bytes at the `Arc<dyn>` boundary, with `Clock` injected from feature 003.
- **FR-003**: `Delivery<T>` MUST expose `envelope`, `attempt: u32`, `stream_sequence: Option<u64>`, and `async fn ack()`, `nak(Option<Duration>)`, `term(reason)`, `progress()`; `Outcome` MUST be `Ack | Retry(Option<Duration>) | Term`.
- **FR-004**: `EventsError` MUST be a `#[non_exhaustive]` `thiserror` enum with `Serialize`, `Deserialize`, `Unavailable`, `Timeout`, `StreamConflict`, `Config`, `Other(#[source] BoxError)`, and `HandlerError` MUST be `Retry(#[source] BoxError) | Permanent(#[source] BoxError)`.
- **FR-005**: The core MUST ship `Memory` bus under feature `mem`: records `published()`, `subject_matches(pattern)` with NATS wildcard semantics (`*`, `>`), `set_failing(bool)`, deterministic redelivery driven by test calls (no timers), and `drain()`.
- **FR-006**: `mbr-events-nats` MUST depend on `async-nats = "0.50"` with JetStream, implement `Publisher`/`Subscriber` for `NatsBus`, set header `Nats-Msg-Id` to the envelope id on every publish, await `PubAck`, and emit `tracing` spans `events.publish`/`events.consume` with OpenTelemetry messaging attributes.
- **FR-007**: `ConsumerLoop { spec: ConsumerSpec, handler, bus }::run(shutdown: impl Future) -> Result<()>` MUST implement US1 semantics: durable pull consumer create-or-recreate, batch fetch (`batch_size` default 32, `expires` default 5s), per-message span, `ack`/`nak(backoff[attempt])`/`term`, `max_deliver` (default 5), dead-letter publish to `<subject>.dead` with headers `Mbr-Error`, `Mbr-Attempts`, `Mbr-Original-Subject`, in-progress acks at `ack_wait/2`, and drain on shutdown with `drain_timeout` default 5s.
- **FR-008**: `ConsumerSpec` MUST carry `stream`, `durable`, `filter_subjects: Vec<String>`, `max_deliver`, `ack_wait` (default 30s), `backoff: Vec<Duration>` (default `[1s, 5s, 30s, 2m, 10m]`), `batch_size`, `concurrency` (default 1), `dead_letter: bool` (default true), all builder-settable with env overrides `NATS_CONSUMER_*`.
- **FR-009**: `ensure_stream(StreamSpec { name, subjects, storage: File, retention, max_age, duplicate_window: 120s })` MUST create the stream if missing, widen `subjects` to the union when present, and MUST include dead-letter subjects for every configured consumer subject.
- **FR-010**: `NatsConfig::from_env` (also a `clap` `NatsArgs` struct, feature 002 conventions) MUST read `NATS_URL`, and exactly one of `NATS_CREDS_FILE`, `NATS_NKEY_SEED[_FILE]`, `NATS_TOKEN[_FILE]`, `NATS_USER` + `NATS_PASSWORD[_FILE]`, into `CredentialSpec { Creds(PathBuf), NKey(SecretString), Token(SecretString), UserPass(String, SecretString), None }`, passing credentials through `ConnectOptions`, never the URL; `Debug` MUST redact.
- **FR-011**: `ConnectionManager` MUST hold the client in `ArcSwap`, reconnect with exponential backoff capped at 4s, publish `ConnState { Connected, Reconnecting, Closed }` on a `tokio::sync::watch`, implement `HealthCheck` (feature 003) reporting unhealthy unless `Connected`, and `drain(timeout)` on shutdown.
- **FR-012**: `Bus::from_env(clock)` MUST return `NatsBus` when `NATS_URL` is set and `Memory` when unset and `allow_inline_fallback` is true (default true only under `cfg(debug_assertions)`), logging one warning on fallback.
- **FR-013**: `mbr-events-nats::kv` MUST provide `Lease::acquire(bucket, key, ttl) -> Option<Lease>` with `renew`/`release` built on KV `create`/`update` with revision checks, and `Switches::load(bucket)`/`watch()` returning `is_enabled(name)`; both MUST have `mem` equivalents with injected `Clock`.
- **FR-014**: `mbr-events-outbox` MUST ship a migration creating `mbr_outbox (id uuid pk, subject text, headers jsonb, payload bytea, created_at, next_attempt_at, attempts int, sent_at, failed_at, last_error text)` with an index on `(sent_at, next_attempt_at)`, `Outbox::enqueue(&mut PgConnection, &Envelope<T>)`, `relay_once(&PgStore, &impl DynPublisher, RelayConfig) -> RelayReport { sent, failed, remaining }`, `spawn_relay(...) -> (JoinHandle, RelayWaker)`, and `HealthCheck` reporting degraded when `remaining` exceeds `backlog_threshold`.
- **FR-015**: The relay MUST claim with `FOR UPDATE SKIP LOCKED` via feature 007 `claim_next`, use `backoff` and `max_attempts` (default 10) from `RelayConfig`, emit metrics `events_outbox_sent_total`, `events_outbox_failed_total`, `events_outbox_backlog` via `tracing` fields consumed by feature 004, and never log payloads.
- **FR-016**: `mbr-events-testkit` MUST export `publisher_suite`, `subscriber_suite`, `consumer_loop_suite` (scripted handler outcomes with asserted ack/nak/term sequence), `outbox_suite`, a `ScriptedHandler`, a `ReplayLog` for deterministic replay of recorded envelopes, and `containers::nats()` (`nats:2-alpine -js`) behind feature `integration` with `#[ignore]`.
- **FR-017**: Every crate in this feature MUST use `#![forbid(unsafe_code)]`, empty default features (`mem`, `integration` opt-in; `mbr-events-nats` has no optional transport feature because it is the adapter), `secrecy` for credentials, and ship an `llms.md` fragment (feature 001).

### Key Entities

- **Event / Envelope / Delivery / Outcome**: the typed message contract, its delivered form with ack controls, and the handler's verdict.
- **Publisher / Subscriber / DynBus / Memory / NatsBus**: the core ports, the object-safe boundary, and the two adapters.
- **ConsumerSpec / ConsumerLoop**: declarative durable consumer configuration and the single shared run loop.
- **StreamSpec**: idempotent stream declaration with subject widening and dead-letter coverage.
- **CredentialSpec / NatsConfig / ConnectionManager / ConnState**: how a process authenticates, connects, reconnects and reports NATS health.
- **Lease / Switches**: KV-backed singleton coordination and runtime toggles.
- **Outbox / RelayConfig / RelayWaker / RelayReport**: transactional enqueue, background relay and its observable state.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: The ten consumer-loop copies in slam-usa and gh-audit are replaceable by `ConsumerLoop::run` with diffs that only delete code and supply a `ConsumerSpec`; each worker's handler body is unchanged.
- **SC-002**: `consumer_loop_suite` passes against `Memory` offline and against the NATS testcontainer with `--features integration`; both runs assert identical ack/nak/term sequences.
- **SC-003**: Under a forced NATS restart during the integration suite, the relay and consumer resume within 10s with no lost or duplicated envelope (deduplicated by `Nats-Msg-Id`).
- **SC-004**: `cargo test --workspace --all-features` passes offline; no test sleeps on wall-clock time (fake `Clock` and test-driven redelivery only).
- **SC-005**: slam `libs/bus` and `outbox.rs` and nats-map `natsmap-nats` connection handling are retired on adoption; slam moves from async-nats 0.38 to 0.50 as part of the same change.
- **SC-006**: `/readyz` in `apps/example-service` reports NATS state, closing the "nobody probes NATS" gap in the research.

## Assumptions

- `Clock`, `HealthCheck` and `ApiError` come from feature 003; `_FILE` env handling and `clap` arg-struct conventions from feature 002; span and metric export from feature 004; `PgStore`, `claim_next` and `StoreError` from feature 007.
- Only NATS JetStream is an adapter in this feature; the core traits are designed so a future `mbr-events-kafka` or Postgres LISTEN/NOTIFY adapter fits without core changes, but neither is in scope.
- Payloads are JSON (`serde_json`) by default; a `codec` extension point exists on `Envelope` encoding but only JSON ships.
- Dead-letter messages are kept in the same stream under `*.dead` subjects; a separate dead-letter stream is an operator choice configured via `StreamSpec`.
- The outbox is Postgres-only, consistent with feature 007's database exception; a SQLite outbox is deferred until a sibling repo needs it.
