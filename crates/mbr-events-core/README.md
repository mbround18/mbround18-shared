# mbr-events-core

Transport-agnostic events: the `Event`/`Envelope` contract, `Publisher`/`Subscriber` ports, the `ConsumerLoop` (ack, backoff nak, term, dead-letter, drain) and an in-memory bus for tests.

```toml
[dependencies]
mbr-events-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["mem"] }
```

Guide: [`docs/guides/events.md`](../../docs/guides/events.md). Spec: [`specs/008-events`](../../specs/008-events/spec.md).

| Type | Role |
|---|---|
| `Event` | `SUBJECT` + `VERSION` on your serde payload type |
| `Envelope<T>` | `id` (UUID v7), `subject`, `occurred_at`, `correlation_id`, `schema_version`, `payload`; `RawEnvelope` is the undecoded form |
| `Publisher` / `Subscriber` | The ports every adapter implements (`publish_raw`, `subscribe_raw`); `DynPublisher`/`DynBus` for `Arc<dyn …>` wiring |
| `ConsumerSpec` → `ConsumerLoop` | One durable consumer: filters, `max_deliver`, `ack_wait`, `Backoff`, batch size, concurrency, dead-letter toggle, `drain_timeout`; `from_env()` overlays `NATS_CONSUMER_*` |
| `Handler<T>` | `async fn(Envelope<T>, HandlerContext) -> Result<Outcome, HandlerError>`; closures qualify |
| `Memory` (feature `mem`) | Bus that records `published()`, `acks()`, `dead_letters()`, redelivers only when told (`redeliver_all`, `redeliver_due`) |
