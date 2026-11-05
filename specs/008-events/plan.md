# Implementation Plan: Events, NATS JetStream and Transactional Outbox

**Branch**: `008-events` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/008-events/spec.md`

## Summary

Deliver four crates that retire the ten hand-copied JetStream consumer loops in slam-usa and gh-audit, slam `libs/bus` and `outbox.rs`, and nats-map's connection manager. `mbr-events-core` owns the typed `Event`/`Envelope`/`Delivery` contract, the RPITIT `Publisher`/`Subscriber` ports with `dyn` wrappers, the shared `ConsumerLoop` (ack/nak/term, attempt-indexed backoff, dead-letter, in-progress acks, drain) written against the core `Subscriber` port so it runs unchanged on the in-memory bus, and the `Memory` bus behind feature `mem`. `mbr-events-nats` implements the ports on `async-nats` 0.50 JetStream: durable pull consumers with create-or-recreate, `Nats-Msg-Id` de-duplication, `ensure_stream` with subject widening and dead-letter coverage, `NatsConfig`/`CredentialSpec` with TLS required by default, a `ConnectionManager` that is a `HealthCheck`, and KV `Lease`/`Switches`. `mbr-events-outbox` adds a Postgres transactional outbox on `mbr-store-postgres` (007) with a `FOR UPDATE SKIP LOCKED` relay. `mbr-events-testkit` ships the conformance suites every adapter runs plus the NATS testcontainer behind `integration`.

## Technical Context

**Language/Version**: Rust 1.99.1 (edition 2024) via `rust-toolchain.toml`

**Primary Dependencies**: `async-nats = "0.50"` (JetStream, KV; `ring` TLS; no `openssl`), `serde`/`serde_json`, `tokio` (`sync`, `time`, `macros`, `rt`), `tokio-util` (`CancellationToken`), `futures` (`Stream`), `tracing`, `uuid` (`v7`, `serde`), `chrono` (`serde`), `secrecy`, `thiserror`, `arc-swap`, `sqlx = "0.9"` via `mbr-store-postgres` (outbox only). Workspace siblings: `mbr-testkit` (003: `Clock`, `FakeClock`), `mbr-health` (003: `HealthCheck`, `Status`, `Readiness`), `mbr-config` (002: `env::secret`, `_FILE` resolution, clap `NatsArgs` under feature `clap`), `mbr-store-postgres` (007: `PgStore`, `StoreError`, `migrate!`). Backoff is a hand-rolled attempt-indexed table in core (research R3); `backon` is not added.

**Storage**: Postgres (outbox table `mbr_outbox`, one migration) through `mbr-store-postgres`; NATS JetStream file-storage streams and KV buckets created idempotently at startup.

**Testing**: `cargo test --workspace --all-features` offline: unit tests, conformance suites against `Memory`, `#[sqlx::test(migrator = "MIGRATOR")]` for the outbox SQL. `--features integration` + `#[ignore]`: `testcontainers` `nats:2-alpine` with `-js` for `NatsBus`, `ConsumerLoop`, `Lease`, `Switches`, reconnect and forced-restart (SC-003). All time comes from `Clock`; redelivery in `Memory` is test-driven (no timers).

**Target Platform**: Linux x86_64 servers and workers (Kubernetes); same crates usable from CLIs and MCP servers (no HTTP dependency in any crate here).

**Project Type**: Library crates in `crates/*`; `apps/example-service` gains a publish endpoint, a worker and the NATS readiness check.

**Performance Goals**: `ConsumerLoop` sustains 1,000 msg/s per process at `concurrency = 8` with p99 handler overhead < 2 ms (span + ack); `relay_once` drains 1,000 pending rows in < 2 s against local Postgres and the Memory bus; reconnect visible in `/readyz` within one reconnect attempt (<= 4 s).

**Constraints**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect` outside tests; `SecretString` for every credential with redacting `Debug`; TLS required unless `danger_plaintext` is set; no payload ever logged; `mbr-events-core` depends on no transport, driver or HTTP crate; empty default features (`mem`, `integration`, `clap` opt-in).

**Scale/Scope**: 4 crates (~5k LOC), 6 contracts, 1 SQL migration, 1 testcontainer helper; replaces ~10 consumer loops, 1 bus, 1 outbox and 1 connection manager across three sibling repos (SC-001, SC-005).

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-events-core` has only `serde`, `serde_json`, `thiserror`, `futures`, `tokio` (sync/time), `tracing`, `uuid`, `chrono`, `secrecy`-free; `Memory` ships in core behind `mem`. `mbr-events-nats` is the only transport adapter; `mbr-events-outbox` is an adapter over `mbr-store-postgres` (database exception: `sqlx::PgConnection` appears in `Outbox::enqueue`). `ConsumerLoop` is written against the core `Subscriber` port, so swapping Memory for NATS touches `main` only. |
| II. Adoptable in one line | PASS | `NatsBus::from_env(clock)`, `ConsumerLoop::builder().spec(..).handler(..).finish().run(shutdown)`, `Outbox::enqueue(&mut tx, &env)`; each crate ships `llms.md`, README and a compiling doctest. |
| III. Modern Rust, strictly linted | PASS | Edition 2024, MSRV 1.99.1, RPITIT traits with `Send` bounds, `DynPublisher`/`DynBus` only at the `Arc<dyn>` boundary, `#[non_exhaustive]` `EventsError`/`HandlerError`, `SecretString` in `CredentialSpec`, features gate `mem`/`integration`/`clap`. |
| IV. Test-first & deterministic | PASS | `mbr-events-testkit` suites (`publisher_suite`, `subscriber_suite`, `consumer_loop_suite`, `outbox_suite`) are written before adapters and run against `Memory` offline and NATS behind `integration`; `FakeClock` drives `Envelope::occurred_at`, lease expiry and relay `next_attempt_at`; `Memory` redelivery is test-driven. |
| V. Observability & operability | PASS | Spans `events.publish`/`events.consume` with `messaging.*` attributes, `traceparent` propagated in headers; `ConnectionManager` and `OutboxHealth` implement `HealthCheck`; `drain(timeout)` on shutdown; credentials from env or `_FILE`; `NATS_URL` and `NATS_*` documented in `contracts/nats-config.md`. |
| Workspace layout | PASS | Four crates under `crates/`, example wiring in `apps/example-service`, migration in `crates/mbr-events-outbox/migrations`. New-crate justification: outbox needs `sqlx` and testkit needs `testcontainers`; neither may leak into core or the NATS adapter (Complexity Tracking). |

Post-design re-check: no violations. The one spec nuance (the shared loop lives in core rather than the NATS crate) is recorded in research R3 and keeps Principle I stricter, not looser.

## Phase 0: Research

See [research.md](research.md). Decisions: self-describing JSON envelope body with `Nats-Msg-Id`, `traceparent`/`tracestate` and `Mbr-*` headers (R1); ack/nak/term/dead-letter semantics with hand-rolled attempt-indexed backoff and per-message `tokio::spawn` panic isolation (R2, R3); `ConsumerLoop` in core over a `Subscriber`-provided `Delivery` stream (R4); `ensure_stream` union-widening with an explicit drift policy (R5); KV leases via `create`/`update` with revision checks and a clock-stamped value (R6); credential loading through `mbr-config::env` and `ConnectOptions`, never the URL (R7); TLS required by default with `danger_plaintext` opt-in (R8); outbox table, claim-in-transaction relay and the at-least-once + `Nats-Msg-Id` dedupe guarantee (R9); reconnect delegated to `async-nats` callbacks with a 4 s cap (R10).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `Event`, `Envelope<T>`, `Delivery<T>`, `Outcome`, `HandlerError`, `Publisher`/`Subscriber`/`DynPublisher`/`DynBus`, `ConsumerSpec`/`ConsumerLoop`, `Backoff`, `StreamSpec`, `Lease`/`Switches`, `CredentialSpec`/`NatsConfig`/`ConnectionManager`/`ConnState`, `OutboxRow`/`RelayConfig`/`RelayReport`/`RelayWaker`, `EventsError`.

### Contracts

- [contracts/envelope.md](contracts/envelope.md): wire format (body JSON, headers, dead-letter headers).
- [contracts/publisher-subscriber.md](contracts/publisher-subscriber.md): port semantics, `Receipt`, `SubscribeSpec`, `dyn` boundary, Memory behaviour.
- [contracts/consumer-loop.md](contracts/consumer-loop.md): lifecycle, ack decision table, backoff, dead-letter, `Readiness` integration, shutdown.
- [contracts/nats-config.md](contracts/nats-config.md): environment variables, credential precedence, TLS policy, `NatsArgs`.
- [contracts/outbox.md](contracts/outbox.md): SQL schema, relay SQL, state machine, guarantees, health.
- [contracts/testkit.md](contracts/testkit.md): conformance suites, `ScriptedHandler`, `ReplayLog`, `containers::nats()`.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/008-events/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── envelope.md
│   ├── publisher-subscriber.md
│   ├── consumer-loop.md
│   ├── nats-config.md
│   ├── outbox.md
│   └── testkit.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/
├── mbr-events-core/
│   ├── Cargo.toml                 # features: default = [], mem
│   ├── llms.md
│   ├── README.md
│   └── src/
│       ├── lib.rs                 # doc header wiring example, re-exports
│       ├── event.rs               # Event trait, Envelope<T>, Codec (JSON only)
│       ├── delivery.rs            # Delivery<T>, AckHandle, Outcome, HandlerError
│       ├── ports.rs               # Publisher, Subscriber, Receipt, SubscribeSpec
│       ├── dyn_bus.rs             # DynPublisher, DynBus, RawDelivery, blanket impls
│       ├── subject.rs             # subject validation + NATS wildcard matching (*, >)
│       ├── backoff.rs             # Backoff table, DEFAULT_BACKOFF
│       ├── consumer/
│       │   ├── mod.rs             # ConsumerSpec, ConsumerLoopBuilder, ConsumerLoop::run
│       │   ├── decide.rs          # pure ack/nak/term decision fn (unit-tested)
│       │   └── dead_letter.rs     # dead-letter envelope + headers
│       ├── error.rs               # EventsError, Result<T>, BoxError
│       └── mem/                   # feature = "mem"
│           ├── mod.rs             # Memory bus: publish/subscribe/published()/set_failing/drain
│           └── redelivery.rs      # test-driven redelivery queue, dedupe window
├── mbr-events-nats/
│   ├── Cargo.toml                 # features: default = [], clap
│   ├── llms.md
│   ├── README.md
│   ├── src/
│   │   ├── lib.rs
│   │   ├── config.rs              # NatsConfig::from_env / from_lookup, NatsArgs (clap), danger_plaintext
│   │   ├── credentials.rs         # CredentialSpec -> ConnectOptions, redacting Debug
│   │   ├── connection.rs          # ConnectionManager, ConnState, HealthCheck impl, drain
│   │   ├── bus.rs                 # NatsBus: Publisher/Subscriber, Bus::from_env fallback
│   │   ├── headers.rs             # header names, traceparent inject/extract
│   │   ├── stream.rs              # StreamSpec, ensure_stream, drift policy
│   │   ├── consumer.rs            # durable pull consumer create-or-recreate, Delivery stream
│   │   ├── kv/
│   │   │   ├── mod.rs
│   │   │   ├── lease.rs           # Lease::acquire/renew/release
│   │   │   └── switches.rs        # Switches::load/watch/is_enabled
│   │   └── error.rs               # async_nats error -> EventsError mapping
│   └── tests/
│       ├── conformance.rs         # publisher/subscriber/consumer_loop suites (integration, #[ignore])
│       ├── reconnect.rs           # stop/start container -> HealthCheck flips (integration)
│       ├── credentials.rs         # each CredentialSpec variant (integration)
│       └── kv.rs                  # lease contention, switches watch (integration)
├── mbr-events-outbox/
│   ├── Cargo.toml                 # features: default = []
│   ├── llms.md
│   ├── README.md
│   ├── build.rs                   # mbr_store_postgres::migrations_build_script!()
│   ├── migrations/
│   │   └── 0001_mbr_outbox.sql
│   ├── src/
│   │   ├── lib.rs                 # MIGRATOR, re-exports
│   │   ├── row.rs                 # OutboxRow, OutboxState
│   │   ├── enqueue.rs             # Outbox::enqueue(&mut PgConnection, &Envelope<T>)
│   │   ├── relay.rs               # relay_once, RelayConfig, RelayReport, spawn_relay, RelayWaker
│   │   └── health.rs              # OutboxHealth: HealthCheck (degraded over backlog_threshold)
│   └── tests/
│       └── outbox.rs              # #[sqlx::test(migrator = "MIGRATOR")] + Memory bus; outbox_suite
└── mbr-events-testkit/
    ├── Cargo.toml                 # features: default = [], integration
    ├── llms.md
    ├── README.md
    ├── src/
    │   ├── lib.rs
    │   ├── events.rs              # fixture events (Ping, OrderPlaced) used by all suites
    │   ├── publisher_suite.rs
    │   ├── subscriber_suite.rs
    │   ├── consumer_loop_suite.rs # ScriptedHandler scripts + asserted ack/nak/term sequence
    │   ├── outbox_suite.rs        # generic over DynPublisher + an OutboxDriver trait
    │   ├── scripted.rs            # ScriptedHandler, Step
    │   ├── replay.rs              # ReplayLog
    │   └── containers.rs          # feature = "integration": nats() -> NatsContainer
    └── tests/
        └── memory.rs              # all suites against Memory (offline; proves the suites)

apps/example-service/
├── src/main.rs                    # + NatsBus::from_env, ConnectionManager in readiness, worker task
└── src/events.rs                  # OrderPlaced event, publish handler, ConsumerLoop wiring
docs/guides/
└── events.md                      # adoption guide (slam/gh-audit migration notes)
```

**Structure Decision**: Four library crates under `crates/` per Principle I. The core carries the loop and the Memory bus so that `consumer_loop_suite` proves the ack/nak/term state machine without NATS; the NATS crate is reduced to transport (connection, durable consumers, streams, KV, headers). The outbox is its own crate because it pulls in `sqlx` through `mbr-store-postgres`, which must not become a dependency of either the core or the NATS adapter. The testkit is its own crate because `testcontainers` must not appear in any production dependency graph and because core cannot dev-depend on a crate that depends on it without confusing `cargo test -p` invocations.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| 4 crates for one capability (constitution asks a new crate to justify not being a module/feature) | `mbr-events-outbox` needs `sqlx`/`mbr-store-postgres`; `mbr-events-testkit` needs `testcontainers`; neither may be pulled into `mbr-events-core` or `mbr-events-nats` consumers. | A `postgres` feature on `mbr-events-nats` would couple the outbox to one transport and put `sqlx` in the adapter's feature graph; a `testkit` module inside core would force `testcontainers` compilation into the core's `--all-features` build and into every dependent's `cargo test --all-features`. |
| `sqlx::PgConnection` in `Outbox::enqueue` public API | Enqueue must join the caller's transaction; a trait over "a transaction" adds nothing over the concrete type. | Permitted by the constitution's database exception; a generic `Tx` trait was rejected as a pointless indirection. |
