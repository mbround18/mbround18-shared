# Contract: Envelope wire format

Stable across all adapters. A message written by `Memory`, `NatsBus` or the outbox relay is byte-identical in body and carries the same header set.

## Body (`Content-Type: application/json`)

```json
{
  "id": "018f6b2c-9d1e-7c3a-8f0e-5a1b2c3d4e5f",
  "subject": "orders.placed",
  "occurred_at": "2026-11-05T12:34:56.789Z",
  "correlation_id": "req-7f3a",
  "schema_version": 1,
  "payload": { "order_id": "o-1", "total_cents": 1999 }
}
```

- `id`: UUID v7, lowercase hyphenated. Unique per envelope; identical across relay retries.
- `subject`: NATS subject the message was published to. No wildcards.
- `occurred_at`: RFC 3339 UTC with millisecond precision, from the injected `Clock`. Informational.
- `correlation_id`: omitted when `None` (`skip_serializing_if`).
- `schema_version`: `Event::VERSION`. Consumers receiving a higher version than they compiled against MUST treat the message as `HandlerError::Permanent` unless the payload still deserialises (unknown fields are ignored by default).
- `payload`: `T` via `serde_json`. Unknown fields ignored; `deny_unknown_fields` is the event author's choice.

## Headers on publish

| Header | Value | Set by |
|---|---|---|
| `Nats-Msg-Id` | `id` | every publisher (dedupe key, JetStream `duplicate_window`) |
| `Content-Type` | `application/json` | every publisher |
| `Mbr-Schema-Version` | `schema_version` as decimal | every publisher |
| `Mbr-Correlation-Id` | `correlation_id` | when present |
| `traceparent`, `tracestate` | W3C trace context of the current span | when a span is active |

Consumers read `traceparent` to parent the `events.consume` span; they MUST NOT require any header to decode the body.

## Headers added on dead-letter

Published to `<original subject>.dead` with the original body unchanged (raw bytes, even if they failed to deserialise):

| Header | Value |
|---|---|
| `Mbr-Error` | one of `deserialize`, `panic`, `permanent`, `max_deliver`, or `other` |
| `Mbr-Error-Detail` | first 512 bytes of the error `Display`; never the payload |
| `Mbr-Attempts` | delivery attempt count at the time of dead-lettering |
| `Mbr-Original-Subject` | the subject the message was consumed from |
| `Mbr-Dead-Lettered-At` | RFC 3339 from `Clock` |
| `Nats-Msg-Id` | `<id>.dead.<attempts>` so a redelivered dead-letter attempt dedupes itself |

Original headers are copied through. The `traceparent` is replaced by the consumer span's context so the dead-letter is attributed to the failing consumption.

## Memory bus equivalence

`Memory::published()` returns `Vec<Published { subject, headers, body: Bytes, envelope: RawEnvelope }>`; `body` is exactly what NATS would carry, and `headers` contains the same set minus `traceparent` when no subscriber is installed. `Memory` dedupes on `Nats-Msg-Id` within a configurable window (default 120 s of `Clock` time) and reports `Receipt::duplicate = true`, matching JetStream.
