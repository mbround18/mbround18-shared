# Contract: ConsumerLoop

`mbr-events-core::consumer::ConsumerLoop`, re-exported by `mbr-events-nats`. The `consumer_loop_suite` asserts the ack/nak/term sequences below against every `Subscriber`.

## Construction

```rust
let loop_ = ConsumerLoop::builder()
    .bus(bus.clone())                               // impl Subscriber + Publisher (publisher for dead-letters)
    .spec(ConsumerSpec::builder("ORDERS", "orders-mailer")
        .filter_subjects(["orders.placed"])
        .max_deliver(5).ack_wait(Duration::from_secs(30))
        .backoff(Backoff::default()).batch_size(32).concurrency(4)
        .from_env()                                 // NATS_CONSUMER_* overlay
        .finish())
    .handler(|env: Envelope<OrderPlaced>, ctx| async move { Ok(Outcome::Ack) })
    .readiness(readiness.clone())                   // optional, mbr-health Readiness
    .finish();
loop_.run(shutdown.cancelled()).await?;
```

Missing `bus`, `spec` or `handler` is a compile error (typestate builder).

## Lifecycle

1. **Prepare**: validate subjects; if the bus is `NatsBus`, `ensure_stream` is NOT called (startup code owns streams); `subscribe(spec.subscribe_spec())` creates or binds the durable pull consumer with `max_deliver`, `ack_wait`, `filter_subjects`, `backoff` (JetStream consumer `backoff` is also set so the broker enforces the table even if the loop dies). On success, `readiness.set("consumer:<durable>", true)` when a `Readiness` was supplied.
2. **Fetch**: pull `batch_size` with `expires`; empty batch is normal and loops. On `ConsumerNotFound`/`StreamNotFound` during fetch: `readiness.set(.., false)`, recreate via `subscribe` with backoff `[1s, 2s, 4s]` capped, log `warn!` once per outage, then `readiness.set(.., true)`.
3. **Dispatch**: up to `concurrency` messages at a time, each in its own `tokio::spawn` with span `events.consume` (fields: `messaging.system`, `messaging.operation.type = "process"`, `messaging.destination.name`, `messaging.message.id`, `messaging.nats.delivery_attempt`, `messaging.nats.stream_sequence`, `messaging.consumer.group.name = durable`), parented to the message `traceparent`. A `progress()` ticker fires every `ack_wait / 2` while the handler runs.
4. **Decide** (pure `decide()`):

| Handler result | attempt < max_deliver | attempt >= max_deliver |
|---|---|---|
| `Ok(Ack)` | ack | ack |
| `Ok(Retry(Some(d)))` | nak(d) | dead-letter(`max_deliver`) + term |
| `Ok(Retry(None))` / `Err(Retry)` | nak(`backoff.delay(attempt)`) | dead-letter(`max_deliver`) + term |
| `Ok(Term)` / `Err(Permanent)` | dead-letter(`permanent`) + term | same |
| deserialise error | dead-letter(`deserialize`) + term | same |
| panic (`JoinError::is_panic`) | dead-letter(`panic`) + term | same |

   - `dead_letter = false`: every "dead-letter + term" becomes plain term.
   - Dead-letter publish fails: nak(`backoff.delay(attempt)`) and `error!` with the message id; never term without a stored copy.
   - Ack/nak/term failing (connection lost): logged at `warn!`; the broker will redeliver.
5. **Metrics via tracing fields**: `events_consumed_total`, `events_retried_total`, `events_dead_lettered_total` (+1 events with `durable`, `subject`, `error` labels); `events_consume_duration_ms` on the span close.
6. **Shutdown**: when `shutdown` resolves: stop fetching, `readiness.set(.., false)`, wait for in-flight handlers up to `drain_timeout` (default 5 s); after the deadline, in-flight messages are left un-acked (broker redelivers) and `run` returns `Ok(())` with a `warn!` naming the count. `run` returns `Err` only for unrecoverable setup errors (`Config`, `Subject`, `StreamConflict`).

## Readiness integration

- With `.readiness(r)`: the loop registers flag `consumer:<durable>` (via `Readiness::flags` at build; the caller includes it in `Readiness::flags(&[..])` or uses `Readiness::flag_dynamic`) and keeps it true only while subscribed and fetching. It also calls `r.last_cycle(now)` after every fetch so `max_cycle_age` catches a stuck loop.
- The NATS connection health is separate (`ConnectionManager` is a hard check); the consumer flag is typically registered soft so one stuck consumer degrades rather than fails readiness.

## Memory expectations (what the suite asserts)

Given `ScriptedHandler` steps `[Retry, Retry, Ack]` and `max_deliver = 5`, `backoff = [1s, 5s, 30s]`, the recorded `acks()` is exactly `[Nak(1s), Nak(5s), Ack]` after two `redeliver_all()` calls. Given `[Permanent]`: `published_matching("*.dead")` has one entry with `Mbr-Error = permanent` and `acks()` is `[Term("permanent")]`. Given `[Retry × 5]` with `max_deliver = 5`: `[Nak(1s), Nak(5s), Nak(30s), Nak(30s), Term("max_deliver")]` and one dead-letter with `Mbr-Attempts = 5`.
