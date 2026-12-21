# mbr-events-testkit

Conformance suites (`publisher_suite`, `subscriber_suite`, `consumer_loop_suite`, `outbox_suite`), deterministic helpers (`ScriptedHandler`, `AckRecorder`, `ReplayLog`, `tracing_capture`) and, behind `integration`, a NATS testcontainer with auth variants.

```toml
[dev-dependencies]
mbr-events-testkit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

Guide: [`docs/guides/events.md`](../../docs/guides/events.md). Spec: [`specs/008-events`](../../specs/008-events/spec.md).
