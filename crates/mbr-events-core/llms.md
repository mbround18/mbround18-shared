## Purpose
Transport-agnostic events contract. `Event` (`SUBJECT`, `VERSION`) on your serde type; `Envelope<T>::new(&clock, payload)` fills `id` (UUID v7), `subject`, `occurred_at`, `correlation_id`, `schema_version`; `RawEnvelope` is the undecoded form and `Published { subject, headers, body, envelope }` the wire shape (`headers::{NATS_MSG_ID, CONTENT_TYPE, MBR_SCHEMA_VERSION, MBR_CORRELATION_ID, MBR_ERROR, MBR_ERROR_DETAIL, MBR_ATTEMPTS, MBR_ORIGINAL_SUBJECT, MBR_DEAD_LETTERED_AT, TRACEPARENT, TRACESTATE}`). Ports: `Publisher::{publish_raw, publish(&Envelope)}`, `Subscriber::subscribe_raw(SubscribeSpec)`, erased as `DynPublisher`/`DynBus` via `boxed_publisher`/`boxed_bus`. `ConsumerSpec::builder(stream, durable).filter/max_deliver/ack_wait/backoff/batch_size/expires/concurrency/dead_letter/drain_timeout/from_env/from_env_prefixed(prefix).finish()?` describes one durable consumer; `ConsumerLoop::builder().bus(b).spec(s).handler(h).readiness(r).clock(c).finish().run(shutdown)` runs it: decode → `Handler<T>` (`async fn(Envelope<T>, HandlerContext { attempt, stream_sequence, headers }) -> Result<Outcome, HandlerError>`; closures qualify) → `Outcome::{Ack, Retry(Option<Duration>), Term}` or `HandlerError::{Retry, Permanent}`; retries follow the attempt-indexed `Backoff`, exhausted or permanent failures are dead-lettered to `<subject>.dead` with `Mbr-*` headers, undecodable bodies dead-letter immediately, shutdown drains in-flight work within `drain_timeout`, and the readiness flag `consumer:<durable>` flips once the subscription is live. `EventsError::{Config, Serialize, Deserialize, Unavailable, Timeout, StreamConflict, Other}`.

## When not to use
- Do not use for request/reply; this is at-least-once pub/sub with durable consumers.
- Do not depend on it for a broker; pick `mbr-events-nats` (or `Memory` for tests).
- Do not build `Envelope` by hand or use `Utc::now()`; `Envelope::new` takes the injected `Clock`.
- Do not rely on exactly-once delivery; `id` is the idempotency key your handler must honour (see the dedupe caveat in `docs/guides/events.md`).

## Features
- `mem`: `Memory::new(clock)` bus for tests and local development: records `published()`, `published_matching(subject)`, `acks()`, `dead_letters()`; redelivers only when told (`redeliver_all`, `redeliver_due`); `set_failing`/`fail_next` inject publish failures; late subscribers see earlier messages only with `SubscribeSpec::replay_from_start`.

## Environment
None read directly. `ConsumerSpec::from_env()` reads the `NATS_CONSUMER_*` overlay through `mbr_config::Lookup` (`MAX_DELIVER` 5, `ACK_WAIT` 30s, `BACKOFF` `1s,5s,30m,2m,10m`, `BATCH_SIZE` 32, `EXPIRES` 5s, `CONCURRENCY` 1, `DEAD_LETTER` true, `DRAIN_TIMEOUT` 5s); `from_env_prefixed("NATS_CONSUMER_MAILER")` scopes it per consumer. Full table: `specs/008-events/contracts/nats-config.md`.

## Wiring example
```rust
#[derive(Serialize, Deserialize)]
struct OrderPlaced { order_id: String, total_cents: u64 }
impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }

let readiness = Readiness::flags(&["consumer:mailer"]);
let spec = ConsumerSpec::builder("ORDERS", "mailer").filter("orders.placed").max_deliver(5).from_env().finish()?;
let worker = ConsumerLoop::builder()
    .bus(bus.clone())                                         // anything implementing Publisher + Subscriber
    .spec(spec)
    .handler(|env: Envelope<OrderPlaced>, ctx: HandlerContext| async move {
        if env.payload.total_cents == 0 { return Err(HandlerError::Permanent("zero total".into())); } // → orders.placed.dead
        send_mail(&env.payload).await.map_err(|e| HandlerError::Retry(e.into()))?;                   // → nak with Backoff[ctx.attempt]
        Ok(Outcome::Ack)
    })
    .readiness(readiness.clone())
    .clock(clock.clone())
    .finish();
tokio::spawn(worker.run(shutdown.cancelled()));

bus.publish(&Envelope::new(clock.as_ref(), OrderPlaced { order_id: "o-1".into(), total_cents: 1200 })).await?;
```

## Test adapter
`Memory::new(FakeClock::epoch())` (feature `mem`): publish, run a `ConsumerLoop`, assert `bus.acks()`; `redeliver_all()` drives the retry path without sleeping; `dead_letters()` lists `<subject>.dead` publishes; `clear()` between cases. Conformance suites live in `mbr-events-testkit`.
