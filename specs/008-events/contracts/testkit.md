# Contract: Events testkit

`mbr-events-testkit`: conformance suites, deterministic helpers and the NATS container. Every adapter crate's tests invoke the suites; the suites are written first (TDD) and proven against `Memory` in `mbr-events-testkit/tests/memory.rs`.

## Suites (async fns, generic over the port)

```rust
pub async fn publisher_suite<P: Publisher>(p: &P, clock: &FakeClock, inspect: impl PublishedInspector);
pub async fn subscriber_suite<B: Publisher + Subscriber>(b: &B, clock: &FakeClock, redeliver: impl Redeliver);
pub async fn consumer_loop_suite<B: Publisher + Subscriber + Clone>(b: B, clock: &FakeClock, redeliver: impl Redeliver, recorder: impl AckRecorder);
pub async fn outbox_suite<D: OutboxDriver>(driver: D, clock: &FakeClock);
```

- `PublishedInspector`: how the suite reads back what was published (`Memory::published()`; for NATS, a `stream.get_last_raw_message_by_subject` wrapper provided by `mbr-events-nats::testkit_support`).
- `Redeliver`: how the suite forces redelivery (`Memory::redeliver_all()`; for NATS, `FakeClock` is irrelevant and the helper waits on the consumer's `ack_wait`, which the NATS conformance test sets to 500 ms, bounded by a 10 s timeout, the only wall-clock wait in the workspace and only behind `integration`).
- `AckRecorder`: how the suite observes ack/nak/term (`Memory::acks()`; for NATS, consumer info `num_ack_pending`/`num_redelivered` plus the dead-letter subject contents).
- `OutboxDriver`: `enqueue_in_tx`, `rollback_case`, `relay_once`, `pending_count` over a `PgStore` + any `DynPublisher`.

Each suite is a sequence of named cases that `panic!` with the case name on failure; a suite is one `#[tokio::test]` per adapter.

### publisher_suite cases
`publish_sets_msg_id_header`, `publish_body_matches_envelope_contract`, `duplicate_id_reports_duplicate_receipt`, `invalid_subject_is_subject_error`, `failing_bus_is_unavailable` (Memory only via `set_failing`), `publish_emits_span_with_messaging_attributes` (tracing test subscriber).

### subscriber_suite cases
`filter_subjects_wildcards`, `attempt_increments_on_redelivery`, `acked_message_not_redelivered`, `nak_redelivers_with_attempt_plus_one`, `term_stops_redelivery`, `max_deliver_stops_redelivery`, `deserialize_failure_yields_raw_delivery`, `durable_resumes_after_resubscribe`, `replay_from_start`.

### consumer_loop_suite cases (ScriptedHandler scripts → exact ack sequence)
`ack_once` → `[Ack]`; `retry_twice_then_ack` → `[Nak(1s), Nak(5s), Ack]`; `retry_with_explicit_delay` → `[Nak(7s), Ack]`; `permanent_dead_letters` → `[Term]` + one `*.dead` with `Mbr-Error = permanent`; `max_deliver_exhausted` → `[Nak, Nak, Nak, Nak, Term]` + dead-letter `Mbr-Attempts = 5`; `panic_dead_letters` → `[Term]` + `Mbr-Error = panic`; `deserialize_dead_letters`; `dead_letter_disabled_terms_only`; `progress_sent_for_slow_handler` (handler awaits a `Notify`; suite asserts a `Progress` record before releasing it); `shutdown_drains_in_flight` (returns `Ok(())`, in-flight acked); `readiness_flag_tracks_subscription`.

### outbox_suite cases
`rollback_publishes_nothing`, `failing_publisher_leaves_pending`, `relay_once_sends_all_and_bus_has_each_once`, `batch_size_respected`, `two_relays_never_double_send` (two concurrent `relay_once` over 1,000 rows), `max_attempts_marks_failed_and_logs_id_not_payload`, `waker_triggers_immediate_pass`, `health_degraded_over_threshold`.

## Helpers

- `ScriptedHandler::new([Step::Ack, Step::Retry(None), Step::Retry(Some(d)), Step::Permanent("why"), Step::Panic, Step::Block(Arc<Notify>)])`: pops one step per delivery (keyed by envelope id so concurrency does not reorder scripts); `calls()` returns `(id, attempt)` pairs.
- `ReplayLog`: `record(&Memory) -> ReplayLog` snapshots `published()`; `replay_into(&impl Publisher)` republishes in order with original ids/headers; `save(path)`/`load(path)` as JSON lines for fixture-driven tests.
- `events::{Ping, OrderPlaced, VersionedV2}` fixture events (`VersionedV2` has `VERSION = 2` for schema tests).
- `tracing_capture()` → `(Guard, Captured)` test subscriber for asserting spans/fields (re-exported from `mbr-testkit` if 003 ships one; otherwise defined here).

## Containers (feature `integration`, tests `#[ignore]`)

```rust
let nats = mbr_events_testkit::containers::nats().await?;   // nats:2-alpine, args ["-js", "-sd", "/data"]
let cfg: NatsConfig = nats.config();                        // danger_plaintext = true, urls = [nats://127.0.0.1:<mapped>]
nats.stop().await?; nats.start().await?;                    // for reconnect / SC-003 tests
```

`NatsContainer` holds the `testcontainers` handle; `with_auth(CredentialKind)` variants start the server with `--user/--pass`, `--auth <token>`, or a generated nkey/creds (via `nkeys` crate + a config file mounted into the container) to cover every `CredentialSpec`. Image tag is pinned (`nats:2.12-alpine`) and overridable with `MBR_TEST_NATS_IMAGE`. CI runs `cargo test --workspace --features integration -- --ignored` in a separate job with Docker.
