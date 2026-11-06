## Purpose
Conformance suites and deterministic helpers for every `mbr-events` adapter. `publisher_suite(&bus, &clock, &inspector)`, `subscriber_suite(&bus, &clock, &redeliver)`, `consumer_loop_suite(&bus, &clock, &inspector, &redeliver)` and `outbox_suite(&driver, &memory_bus, &clock)` assert the behaviour the ports promise (headers, subject validation, redelivery order, dead-letter headers, drain, outbox claim/retry/fail) so `Memory` and `NatsBus` stay interchangeable. `events::{STREAM, SUBJECTS, Ping, OrderPlaced}` are fixture events on `tests.>`; `ScriptedHandler`/`Step` answer a sequence of `Ack`/`Retry`/`Permanent` outcomes; `AckRecorder` captures what the loop decided; `ReplayLog::from_published` reconstructs ordering from a bus; `Redeliver` abstracts "force redelivery now" over `Memory` and NATS; `tracing_capture` collects spans/events for assertions; `util::{unique_token, unique_durable}` keep parallel tests apart. With `integration`, `containers::{nats, with_auth, restartable}` start `nats:2-alpine` (token, user/password, NKey and operator-mode creds variants, and a server that can be stopped and restarted on a pinned port).

## When not to use
- Do not depend on it outside `[dev-dependencies]`.
- Do not use the containers in unit tests; keep them behind `#[ignore = "needs Docker"]` and `--features integration`.
- Do not assert on wall-clock timing; drive time with `FakeClock` and redelivery with `Redeliver`.

## Features
- `integration`: `containers::nats()` and the `NatsContainer` auth variants (needs Docker).

## Environment
None. Container tests set `NATS_DANGER_PLAINTEXT` on the config they build because the test server has no certificate.

## Wiring example
```rust
#[tokio::test]
async fn memory_conforms() {
    let clock = FakeClock::epoch();
    let bus = Memory::new(clock.clone());
    publisher_suite(&bus, &clock, &bus).await;            // Memory is its own PublishedInspector and Redeliver
    subscriber_suite(&bus, &clock, &bus).await;
    consumer_loop_suite(&bus, &clock, &bus, &bus).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn nats_conforms() {
    let server = containers::nats().await.unwrap();
    let clock = FakeClock::epoch();
    let bus = NatsBus::connect_with_clock(&server.config(), Arc::new(clock.clone())).await.unwrap();
    bus.ensure_stream(&StreamSpec::new(STREAM, SUBJECTS)).await.unwrap();
    publisher_suite(&bus, &clock, &bus).await;
    consumer_loop_suite(&bus, &clock, &bus, &bus).await;
}
```

## Test adapter
This crate is the test adapter; it has none of its own.
