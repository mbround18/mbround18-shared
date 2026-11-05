# Contract: Publisher and Subscriber ports

Defined in `mbr-events-core::ports`; implemented by `Memory` (core, `mem`) and `NatsBus` (`mbr-events-nats`). The `publisher_suite` and `subscriber_suite` in `mbr-events-testkit` are the executable form of this contract.

## Publisher

- `publish(env)`: encodes per `contracts/envelope.md`, sets headers, awaits broker acknowledgement, returns `Receipt { id, stream, sequence, duplicate }`.
  - Success means the broker persisted the message (JetStream `PubAck`) or Memory recorded it. Core NATS (non-JetStream) publish is not offered.
  - `duplicate = true` when the broker reported a duplicate `Nats-Msg-Id`; this is `Ok`, not an error.
  - Errors: `Unavailable` (not connected, no responders), `Timeout` (no `PubAck` within `request_timeout`), `Serialize`, `Subject` (invalid subject), `Config` (subject not covered by any known stream, when `NatsBus` was built with `strict_streams`).
  - Emits span `events.publish` with `messaging.system = "nats"` (Memory uses `"memory"`), `messaging.operation.type = "publish"`, `messaging.destination.name = <subject>`, `messaging.message.id = <id>`, `messaging.message.body.size`.
- `publish_raw(raw, headers)`: same, from an already-encoded envelope (outbox relay, dead-letter copy). Caller-supplied headers win over derived ones except `Nats-Msg-Id`, which is always `raw.id` unless the caller sets it explicitly (dead-letter case).
- `publish` is cancel-safe: dropping the future before completion may or may not have published; callers needing certainty use the outbox.

## Subscriber

- `subscribe::<T>(spec)` returns a `Stream<Item = Delivery<T>>` that:
  - yields only messages whose subject matches one of `spec.filter_subjects` (NATS wildcard semantics);
  - sets `attempt` to the broker's delivery count (Memory increments on each redelivery);
  - never yields a message acked/termed through its `AckHandle` again;
  - yields a message again (with `attempt + 1`) after `nak` or after `ack_wait` without ack (NATS: broker timer; Memory: `Memory::redeliver_due(&clock)` / `redeliver_all()` called by the test);
  - stops redelivering after `max_deliver` (NATS consumer setting; Memory enforces the same count);
  - ends when the subscriber is dropped or the bus is `drain()`ed.
- `Delivery::ack/nak/term/progress` map to JetStream `Ack`, `Nak(Some(delay))`, `Term`, `Progress`. In Memory they append to `Memory::acks()` as `AckEvent { id, attempt, kind: Ack | Nak(Option<Duration>) | Term(String) | Progress }`.
- Deserialise failure does not end the stream: the item is `Delivery { envelope: Err(Deserialize), raw, .. }` so the loop can dead-letter it.
- Durable semantics: with `spec.durable = Some(name)` the position survives resubscription (NATS: durable consumer; Memory: per-durable cursor). `replay_from_start = true` starts from the first retained message instead of new messages only.

## dyn boundary

- `Arc<dyn DynBus>` is the type business code stores. `DynPublisher::publish_raw` and `DynBus::subscribe_raw` are the only object-safe methods; typed `publish::<T>` / `subscribe::<T>` are provided again on `Arc<dyn DynBus>` through an extension impl, so call sites read identically for `Memory`, `NatsBus` and `Bus`.
- Swapping adapters changes only the expression that builds the `Arc`.

## Memory specifics

- `Memory::new(clock)`; `published()`, `published_matching("orders.*")`, `acks()`, `set_failing(bool)` (publish returns `Unavailable`, subscribe streams keep working), `fail_next(n)`, `redeliver_due(&clock)`, `redeliver_all()`, `drain()` (ends all streams), `clear()`.
- No background tasks, no timers: everything is driven by test calls. Deterministic ordering: messages are delivered in publish order per subscriber.
