# mbr-events-nats

NATS JetStream adapter for `mbr-events-core`: TLS-by-default `ConnectionManager` with a `HealthCheck`, `NatsBus` publisher and durable pull consumers, `ensure_stream`, credential loading from `NATS_*`, KV leases and switches.

```toml
[dependencies]
mbr-events-nats = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.3.0", features = ["clap", "mem"] }
```

Guide: [`docs/guides/events.md`](../../docs/guides/events.md). Spec: [`specs/008-events`](../../specs/008-events/spec.md). Environment: [`contracts/nats-config.md`](../../specs/008-events/contracts/nats-config.md).

```rust
let bus = Bus::from_env(clock.clone()).await?;                  // NATS_URL → NatsBus; unset in a debug build → Memory + one warning
if let Bus::Nats(nats) = &bus {
    nats.ensure_stream(&StreamSpec::new("ORDERS", ["orders.>"])).await?;
    checks = checks.hard("nats", nats.connection().clone());  // ConnectionManager: HealthCheck
}
bus.publish(&Envelope::new(clock.as_ref(), OrderPlaced { .. })).await?;
```

Integration tests need Docker: `cargo test -p mbr-events-nats --all-features -- --ignored` (or `make integration-events`).
