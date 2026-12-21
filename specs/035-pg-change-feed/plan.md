# Implementation Plan: mbr-feed, a Postgres change feed tailed by cursor and woken by LISTEN/NOTIFY

**Branch**: `035-pg-change-feed` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/035-pg-change-feed/spec.md`

## Summary

Two new crates move ThunderForge's proven delivery path here.

**`mbr-feed-core`**: the rules and the loop, with no database.
- `Relay`: what has been sent and where the cursor has settled. It applies the commit-grace rule (R3) and has no I/O.
- `EventSource` and `EventSink` ports, both async (R2).
- `Feed`: the delivery loop.
  - It starts after the newest row, waiting for the database rather than guessing (R6).
  - It polls on a timer and when woken, with a minimum gap between polls.
  - Each poll runs in its own task with a timeout, so a hang, an error or a panic is counted and the loop goes on.
  - It reports liveness through `FeedMetrics`.
- `TopicRouter`: per-topic fan-out that reaps idle topics (R8).
- Feature `mem`: a scripted in-memory source for tests and local development.

**`mbr-feed-postgres`**: the Postgres adapter.
- `PgListenerHub`: the one listening connection per process, on its own one-connection pool (R5).
  - Any number of channels can subscribe to it: 035's feed uses it to wake, and 036 to receive invalidations.
  - After a reconnect it reports a gap, because notifications may have been missed.
- `PgSource`: reads rows after the cursor from a table, along with the database's own clock (R4).
- `notify_trigger_sql`: the trigger that wakes listeners on insert (R9).
- Health checks for the listener and for feed liveness.

ThunderForge then deletes `thunderforge-pg` and `thunderforge-pg-sockets` (SC-005).

## Technical Context

**Language/Version**: Rust 2024, the workspace toolchain.

**Primary Dependencies**:
- Core: `tokio` (`sync`, `time`, `rt`, as `mbr-events-core` uses), `thiserror`, `tracing`; feature `otel`: `opentelemetry`.
- Adapter: `sqlx` (`postgres`, `runtime-tokio`, `tls-rustls-aws-lc-rs`, `chrono`), `chrono` (row stamps from `timestamptz`), `mbr-health`.
- Tests: `mbr-store-testkit` containers (feature `integration`).

All are already workspace dependencies; nothing new is added.

**Storage**: the service's own append-only table in PostgreSQL. The crates create no tables; the trigger SQL is offered for the service's migrations.

**Testing**:
- Core: deterministic tests on a paused tokio clock with the scripted `mem` source. They cover every relay interleaving, hangs, errors, panics, wake storms, start-up waits and router reaping.
- Adapter: integration tests against a real Postgres (feature `integration`):
  - out-of-order commits staged 100 times (SC-001);
  - wake latency (SC-002);
  - the listener killed with `pg_terminate_backend` to check the reconnect and its gap notice;
  - the trigger.

**Target Platform**: Linux servers on tokio.

**Project Type**: library crates.

**Performance Goals**:
- 95% of rows reach subscribers within 100 ms of commit when woken (SC-002).
- A poll with nothing new costs one indexed query.
- 1,000 wakes in a burst become a few polls.

**Constraints**:
- No row contents in logs or metrics (FR-014).
- Exactly one listening connection per process (FR-007).
- Defaults: poll interval 100 ms, poll timeout 15 s, wake gap 10 ms, commit grace 2 s, batch 500.

**Scale/Scope**: ThunderForge's `world_events`, thousands of rows a minute at peak across worlds, with a few hundred topics active per process.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-feed-core` has no database or vendor dependency (tokio sync and time only, as `mbr-events-core`). `mbr-feed-postgres` is the adapter; `sqlx` types appear only there, which the database exception allows. |
| I. In-memory adapter | PASS | Feature `mem`: `MemSource`, a scripted, inspectable source. `TopicRouter` is the in-memory sink. |
| II. One line, one file | PASS | README wiring doctests for both crates, `llms.md` each, a guide at `docs/guides/feed.md`, and a CHANGELOG entry. |
| III. Strict Rust | PASS | `#![forbid(unsafe_code)]`; `thiserror` `#[non_exhaustive]` errors; `default = []`; pedantic and nursery clippy; RPITIT ports. |
| IV. Deterministic tests | PASS | Core tests run on a paused clock with no sleeps or sockets. Container tests sit behind `integration`. The core exports `testkit::source_conformance!` for adapters (R11). |
| V. Observability | PASS | `FeedMetrics` with OpenTelemetry instruments (feature `otel`), labelled by the feed's configured name. Spans `feed.poll` and `feed.listener`. Health checks for the listener and feed liveness. |

**Post-design re-check**: PASS. The hub's API carries payloads, so 036 builds on it without changes here.

## Project Structure

### Documentation (this feature)

```text
specs/035-pg-change-feed/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/api.md
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-feed-core/
├── Cargo.toml           # features: mem, otel, testkit; default = []
├── README.md, llms.md
├── src/
│   ├── lib.rs
│   ├── error.rs         # FeedError (source errors), ConfigError
│   ├── stamp.rs         # RowStamp, Stamped, Batch
│   ├── relay.rs         # Relay: absorb(batch) -> rows to send; settle rule (R3)
│   ├── ports.rs         # EventSource, EventSink
│   ├── feed.rs          # Feed::builder(..).spawn(); FeedHandle (wake, stop, metrics)
│   ├── config.rs        # FeedConfig defaults and validation
│   ├── metrics.rs       # FeedMetrics (atomics) + otel instruments
│   ├── router.rs        # TopicRouter<K, T>, RouterSink
│   ├── mem.rs           # feature mem: MemSource
│   └── testkit.rs       # feature testkit: source_conformance!
└── tests/
    ├── relay.rs         # every interleaving, pruning, gaps (US1)
    ├── feed.rs          # wakes, gap, timeouts, errors, panics, start-up wait (US2, US3)
    └── router.rs        # fan-out, lag, reap (US4)

crates/mbr-feed-postgres/
├── Cargo.toml           # features: otel, integration; default = []
├── README.md, llms.md
├── src/
│   ├── lib.rs
│   ├── error.rs
│   ├── hub.rs           # PgListenerHub: one connection, channels, Notice::{Payload, Gap}
│   ├── source.rs        # PgSource<T>: rows after a cursor + clock_timestamp()
│   ├── trigger.rs       # notify_trigger_sql(table, channel); identifier validation
│   └── health.rs        # HealthCheck for the hub and for a feed's liveness
└── tests/
    ├── source.rs        # source_conformance! against Postgres (integration)
    ├── race.rs          # out-of-order commits x100 (SC-001)
    ├── wake.rs          # latency, storm coalescing, listener killed -> gap (SC-002)
    └── trigger.rs

docs/guides/feed.md
```

**Structure Decision**: core plus adapter, like `mbr-events-core` and `mbr-events-nats`. The hub lives in the adapter because it holds a Postgres connection. 036's cache uses it through the adapter's `Notice` stream, so the cache core stays database-free.

## Complexity Tracking

No violations.

The one judgement call is putting `TopicRouter` in the core instead of a crate of its own. It is about 150 lines with no dependencies beyond tokio, and every feed consumer needs one (FR-012).
