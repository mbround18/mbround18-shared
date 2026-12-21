# Research: mbr-feed (035)

ThunderForge's code is the baseline: `crates/thunderforge-pg/src/delivery.rs`, `crates/thunderforge-pg-sockets/src/{cursor,relay,router}.rs` and `crates/thunderforge-server/src/network/listener.rs` (their spec 109). Where this plan departs from it, the entry says why.

## R1: Crate split

**Decision**: `mbr-feed-core` (rules, ports, loop, router, `mem`) and `mbr-feed-postgres` (hub, source, trigger, health).

**Rationale**: the constitution's core-plus-adapter rule. The relay and the loop are where every bug ThunderForge found lived, and they need no database to test.

**Alternatives**:
- One crate with a `postgres` feature: it breaks the rule that a core has no driver.
- Putting the feed in `mbr-events-core`: that bus has acknowledgements and redelivery per consumer, a different contract (durable consumer versus per-process tail).

## R2: Async ports, each poll in its own task

**Decision**: `EventSource::poll` and `high_water` are `async fn` (RPITIT, `Send`). The loop spawns each poll as a task and waits on it with `tokio::time::timeout`. A `JoinError` that is a panic is counted as a panic. A source that must block wraps itself in `spawn_blocking`.

**Rationale**: ThunderForge's source is blocking because its pool lives on another runtime; sqlx here is async. Spawning keeps the panic isolation ThunderForge needed. A timed-out poll's task is aborted: unlike a blocking thread it can be cancelled, and the abort drops the sqlx query.

**Alternatives**: a blocking trait like ThunderForge's would push `spawn_blocking` onto every async source for no gain.

## R3: The settle rule and the relay

**Decision**: keep ThunderForge's rule unchanged.
- Rows are delivered as soon as they are seen.
- The cursor advances, in ascending id order, through rows whose stamp is older than `now − commit_grace`, stopping at the first younger row.
- The relay remembers sent ids above the cursor and forgets exactly those at or below it.

**Rationale**: it is proven by their staged race test, and the relay was extracted after a burst-shaped failure. A missing id is never "seen". A row older than the grace means every lower id was taken more than the grace ago, so its transaction has committed or rolled back (R4 makes that true).

**Alternatives**:
- `pg_current_snapshot()`'s xmin as a horizon is exact, but needs the writer to store `txid_current()` per row and can stall behind any long transaction in the database, including unrelated ones.
- Logical replication is out of scope.

## R4: Whose clock, and which timestamp

**Decision**:
- **"Now" comes from the database:** `PgSource` selects `clock_timestamp()` in the same statement as the rows, and `Batch { rows, now }` carries it.
- **The stamp column:** the guide requires it to default to `clock_timestamp()`, not `now()`.

**Rationale**:
- ThunderForge compares the database's `created_at` with the app's `Utc::now()`, so clock skew between hosts shrinks or stretches the grace. Reading both from the database removes that.
- `now()` is the transaction's start time. A long transaction that inserts at its end gets an old stamp while its id is new, so the rule could settle past a lower id still in flight. `clock_timestamp()` is taken at insert, next to the id.

**Alternatives**: a skew allowance in config is a guess that would need tuning per deployment.

## R5: One listener per process (`PgListenerHub`)

**Decision**:
- The hub owns one `sqlx::PgListener` on a dedicated pool with `max_connections = 1`, built from the app pool's connect options and named `mbr-feed-listener` in `pg_stat_activity`.
- Channels are added at run time with `hub.subscribe("channel")`, which returns a `tokio::sync::broadcast::Receiver<Notice>`.
- `Notice::Payload(String)` carries a notification.
- `Notice::Gap` is sent to every subscriber when the connection was lost (`try_recv` returning `Ok(None)`), and on the first connection.
- On failure the hub reconnects with backoff (250 ms doubling to 30 s), logging once per state change, never per attempt.

**Rationale**: FR-007, and 036 needs payloads and gap notices. sqlx's listener reconnects and re-listens on its own, and `Ok(None)` is its signal that notifications may have been lost.

**Alternatives**: one listener per feed, which is ThunderForge's original and costs a connection per feature.

## R6: Where to start

**Decision**:
- `Start::AfterNewest` (the default) waits for `high_water()` to succeed, retrying every `max(poll_interval, 500 ms)`.
- `Start::After(id)` is for a consumer that persists its own cursor.
- There is no `Start::Beginning`; `After(0)` says it explicitly.

**Rationale**: FR-004. ThunderForge shipped a cursor at `i64::MAX` once. Waiting is visible in the metrics (no polls yet), while guessing is not.

## R7: Timing and wakes

**Decision**:
- The loop waits for whichever comes first: the poll interval, a wake (`tokio::sync::Notify`, which keeps one permit, so a wake during a poll is not lost), or stop.
- It then sleeps whatever remains of `wake_gap` since the last poll began.
- The feed subscribes to its channel on the hub and turns every `Notice` into a wake.

**Rationale**: ThunderForge's semantics: a wake only shortens the wait.

## R8: Topic router

**Decision**:
- `TopicRouter<K: Eq + Hash + Clone, T: Clone>` keeps one `broadcast` channel per topic (capacity configurable, default 256).
- `subscribe(k)`; `publish(k, t) -> usize` returns the receivers reached.
- `reap()` drops topics with no receivers.
- `RouterSink::new(router, |row| topic)` adapts it to `EventSink`.
- A lagging subscriber gets tokio's `RecvError::Lagged(n)`.

**Rationale**: FR-012. It is ThunderForge's `WorldRouter` generalised from `Uuid` keys.

## R9: The trigger

**Decision**: `notify_trigger_sql(table, channel) -> Result<String>` returns a statement-level `AFTER INSERT` trigger that runs `pg_notify(channel, '')`.
- Identifiers are validated (`[a-z_][a-z0-9_]{0,62}`, optionally schema-qualified) and quoted.
- The service puts the SQL in its migrations.
- `install_notify_trigger(&pool, ..)` runs it, for tests and quick starts.

**Rationale**:
- A statement-level trigger sends one notification per insert statement, and Postgres folds identical notifications within a transaction.
- An empty payload: notifications only wake, so nothing in them is trusted.

## R10: Metrics and health

**Decision**:
- `FeedMetrics` holds atomics: `polls`, `sent`, `dropped`, `errors`, `panics`, `timeouts`, `wakes`, `cursor`, `started`.
- With `otel`: observable counters `mbr_feed.polls` and the rest, plus a gauge `mbr_feed.cursor`, all labelled `feed=<name>`.
- Health: `FeedHealth` fails readiness if `polls` hasn't moved in `3 × max(poll_interval, poll_timeout)`. `HubHealth` reports degraded while the listener is down, because delivery still works on the timer.

**Rationale**: FR-010 and SC-004, and their `DeliveryMetrics` almost unchanged.

## R11: Conformance for sources

**Decision**: the core's `testkit::source_conformance!(make_source, insert_rows)` checks:
- rows come back after the cursor, ascending and bounded by the batch size;
- `high_water` is right on an empty and a full table;
- `now` is returned.

The `mem` source and `PgSource` both run it.

**Rationale**: constitution IV.
