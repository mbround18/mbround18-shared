# Feature Specification: mbr-feed, a Postgres change feed tailed by cursor and woken by LISTEN/NOTIFY

**Feature Branch**: `035-pg-change-feed`

**Created**: 2026-12-21

**Status**: Draft

**Input**: ThunderForgeVTT's answer to "what should be shared" (2026-12-21), adopted by the owner the same day. It is not blocking. The design is proven in their `crates/thunderforge-pg` (`delivery.rs`), `crates/thunderforge-pg-sockets` (`cursor.rs`, `relay.rs`, `router.rs`) and the server's `network/listener.rs` (their spec 109). Spec 036, cache invalidation across replicas, reuses this spec's listener.

## Context

A service on Postgres often appends rows to a table (world events, notifications, audit entries) and wants every process to push new rows to its connected clients as they land, without running a message broker. The obvious designs each lose events silently:

- **Delivering by notification.** A notification reaches only a listener connected at that moment. A dropped connection, a reconnect or a process still starting misses it, and nothing records the loss.
- **Advancing the cursor to the highest id seen.** Ids are taken when a row is inserted but become visible when its transaction commits, and those orders can differ. If a poll sees id 103 before id 102 commits, a cursor at 103 never returns 102.
- **Guessing where to start.** Starting at zero replays the whole table to every client; starting at the largest possible id delivers nothing, ever. ThunderForge shipped the second once.
- **Running a blocking query on the async runtime.** It stalls every other task scheduled there.
- **Waiting on a hung query.** A connection whose peer vanished can block forever, and the loop stops without a word.

ThunderForge fixed each of these and wrote tests that stage the failures. This spec moves that work here so any project can tail a table correctly.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - New rows reach subscribers, none lost and none twice (Priority: P1)

A service developer points the feed at an append-only table and a fan-out target. Every row committed after the feed starts is delivered exactly once per process, in id order as far as commits allow, including rows whose transactions commit out of id order.

**Why this priority**: It is the feature. A feed that loses or repeats events is worse than none, because nothing says so.

**Independent Test**: Against a real database, two transactions take ids 102 and 103, 103 commits first, and a poll runs between the commits. Both rows are delivered, each once.

**Acceptance Scenarios**:

1. **Given** a running feed, **When** rows are committed in id order, **Then** each is delivered once, in order.
2. **Given** two transactions holding ids 102 and 103, **When** 103 commits, a poll runs, then 102 commits, **Then** 102 is still delivered and neither row is delivered twice.
3. **Given** a transaction that took an id and rolled back, **When** later rows commit, **Then** delivery continues past the gap once the commit grace has passed.
4. **Given** a table with existing rows, **When** the feed starts, **Then** it delivers only rows committed after it started, never the backlog.
5. **Given** the database is unreachable when the feed starts, **When** it becomes reachable, **Then** the feed starts from the newest row at that moment, without guessing a starting point.

---

### User Story 2 - Low latency from a wake, correctness from the poll (Priority: P1)

The table's writer sends a notification on commit. The feed polls as soon as it is woken, so rows arrive in milliseconds rather than at the next timer tick, while a missed notification costs only latency.

**Why this priority**: Live clients need fast delivery; the poll alone means waiting up to a full interval.

**Independent Test**: With a long poll interval, a committed row with a notification arrives well before the interval elapses; with the listener disconnected, the same row still arrives by the next timed poll.

**Acceptance Scenarios**:

1. **Given** a poll interval of 1 s, **When** a row commits and notifies, **Then** it is delivered within 100 ms.
2. **Given** the listening connection is down, **When** a row commits, **Then** it is delivered by the next timed poll, and the listener reconnects with backoff on its own.
3. **Given** a burst of 1,000 notifications, **When** they arrive within a few milliseconds, **Then** they coalesce into a few polls, never one poll per notification, with a minimum gap between polls.
4. **Given** a process serving several feeds and other listeners (spec 036), **When** it runs, **Then** it holds exactly one listening connection, separate from the connections that serve requests.

---

### User Story 3 - A stalled feed is visible, and keeps going (Priority: P2)

An operator can tell a feed that has stopped from a table nobody is writing to, and a hung or failing query does not stop delivery for good.

**Why this priority**: The quietest failure in ThunderForge's history was a frozen delivery loop that looked like an idle table.

**Independent Test**: An event source that hangs, errors or panics on some polls; the feed keeps polling, and the counters show each case.

**Acceptance Scenarios**:

1. **Given** a poll that does not return within the poll timeout, **When** the timeout passes, **Then** the feed abandons it, counts a timeout and polls again.
2. **Given** a poll that fails or panics, **When** it does, **Then** the feed counts an error or a panic and continues.
3. **Given** a running feed, **When** an operator reads its metrics, **Then** they see polls, rows sent, rows that reached nobody, errors, panics, timeouts, wakes and the cursor position; polls rising with sent flat means an idle table, polls flat means a stalled loop.
4. **Given** a feed, **When** it is asked to stop, **Then** it stops promptly; otherwise it runs for the life of the process.

---

### User Story 4 - Fan rows out by topic (Priority: P2)

Each row belongs to a topic (a world, a room, a user). Subscribers receive only their topic's rows, and topics nobody watches cost nothing.

**Why this priority**: Every consumer needs routing; without a shared router each one rebuilds it.

**Independent Test**: Two subscribers on different topics and one on none; each receives only its topic's rows; an unwatched topic's entry is reclaimed.

**Acceptance Scenarios**:

1. **Given** subscribers to topics A and B, **When** a row for A is published, **Then** only A's subscribers receive it, and the publish reports how many it reached.
2. **Given** a row for a topic with no subscribers, **When** it is published, **Then** it is counted as reaching nobody, which is normal, not an error.
3. **Given** a topic whose subscribers have all left, **When** idle topics are reaped, **Then** its entry is removed.
4. **Given** a slow subscriber, **When** it falls behind, **Then** it learns it lagged, and other subscribers are unaffected.

### Edge Cases

- A transaction holds an id longer than the commit grace: its row can be missed. The grace is configurable and the limit is documented.
- The table is empty at start: the feed starts after zero and delivers the first row.
- The cursor lags behind delivery, so each poll re-reads recent rows; the feed remembers what it sent and forgets only what the cursor has passed.
- The listening connection fails repeatedly: polls continue on the timer, and the reconnect attempts are logged and counted, not spammed.
- The event source returns more rows than a batch allows: the next poll continues from the cursor.
- A notification payload is ignored by the feed: notifications only wake.
- The process shuts down mid-poll: the feed stops without delivering a partial batch twice.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The feed MUST deliver every row committed after it starts at least once and, within one process, at most once.
- **FR-002**: The cursor MUST advance only past rows older than a commit grace (default 2 s, configurable), so a lower id that commits late is still read. Rows MUST be delivered as soon as they are seen; only the cursor waits.
- **FR-003**: The feed MUST remember which rows it has delivered beyond the cursor and forget them exactly when the cursor passes them.
- **FR-004**: The feed MUST start after the table's newest row, waiting for the database if necessary, and MUST NOT start from a guessed position.
- **FR-005**: Notifications MUST only shorten the wait before the next poll; delivery MUST come only from polls. A wake that arrives during a poll MUST NOT be lost.
- **FR-006**: Polls MUST be at least a minimum gap apart (default 10 ms), so a storm of wakes coalesces.
- **FR-007**: A process MUST use one listening connection for all channels, kept apart from request connections, reconnecting with backoff. Other features (spec 036) MUST be able to subscribe to their own channels on it, receiving payloads.
- **FR-008**: Each poll MUST run off the async workers and MUST be abandoned after a poll timeout (default 15 s).
- **FR-009**: A failing or panicking poll MUST be counted and MUST NOT stop the feed.
- **FR-010**: The feed MUST expose counters for polls, rows sent, rows that reached nobody, errors, panics, timeouts and wakes, and the cursor position, readable in process and as OpenTelemetry metrics.
- **FR-011**: The source of rows and the target of delivery MUST be ports, so the delivery rules can be tested with no database, and other stores could be adapted.
- **FR-012**: A topic router MUST fan rows out to per-topic subscribers, report how many each row reached, tell lagging subscribers they lagged, and reap topics nobody watches.
- **FR-013**: The Postgres adapter MUST provide the listener, a source over a table with an id column and a creation time, and a way to install the notifying trigger.
- **FR-014**: Delivery MUST NOT log or record row contents; metrics carry fixed labels only.

### Key Entities

- **Row stamp**: a row's id and creation time; all the cursor rule needs.
- **Relay**: what has been sent and where the cursor has settled; no I/O.
- **Event source**: the port that reads rows after a cursor and the newest id.
- **Event sink**: the port that delivers a row and reaps idle state.
- **Wake listener**: the one listening connection per process, serving many channels.
- **Topic router**: per-topic fan-out to subscribers.
- **Feed metrics**: the liveness counters and cursor.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In a test that stages out-of-order commits against a real database 100 times, every row is delivered and none twice.
- **SC-002**: With notifications working, 95% of rows reach subscribers within 100 ms of commit; with notifications cut, every row still arrives within one poll interval.
- **SC-003**: A hung, failing or panicking source never stops delivery; after it recovers, the next row is delivered within one poll interval.
- **SC-004**: An operator can tell a stalled feed from an idle table from the metrics alone, with no debugger.
- **SC-005**: ThunderForge replaces `thunderforge-pg` and `thunderforge-pg-sockets` with these crates and deletes them, with its own delivery tests passing unchanged in intent.

## Assumptions

- The table is append-only with a monotonically assigned id (for example `BIGSERIAL`) and a creation timestamp set at insert.
- Transactions that write the table are short; the commit grace covers them.
- Delivery is per process: each process tails the table for its own clients. Exactly-once across processes is not a goal; durability is the table's.
- Rows are small enough to read in batches; the batch limit is the source's.
- Postgres is the first adapter; the core has no database dependency.

## Out of Scope

- Durable consumers with acknowledgements and redelivery: that is the `mbr-events-*` bus.
- Replaying history to a client that reconnects: a client asks the API for what it missed.
- Logical replication or change data capture.
- Cache invalidation: spec 036, on the same listener.
