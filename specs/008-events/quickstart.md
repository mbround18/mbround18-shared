# Quickstart: Events

```toml
mbr-events-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["mem"] }
mbr-events-nats = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

```rust
#[derive(Serialize, Deserialize)] struct OrderPlaced { order_id: String }
impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }

let clock = Arc::new(SystemClock);
let bus = Bus::from_env(clock.clone()).await?;                  // NATS_URL set -> NatsBus (TLS required); unset in debug -> Memory + warn
if let Bus::Nats(n) = &bus { n.ensure_stream(&StreamSpec::new("ORDERS", ["orders.>"])).await?; }
health.hard("nats", bus.health_check());                         // ConnectionManager implements HealthCheck

bus.publish(Envelope::new(&*clock, OrderPlaced { order_id: "o-1".into() })).await?;

ConsumerLoop::builder().bus(bus.clone())
    .spec(ConsumerSpec::builder("ORDERS", "orders-mailer").filter_subjects(["orders.placed"]).from_env().finish())
    .handler(|env: Envelope<OrderPlaced>, _ctx| async move { send_mail(&env.payload).await.map(|_| Outcome::Ack).map_err(HandlerError::Retry) })
    .finish().run(shutdown.cancelled()).await?;
```

Outbox: `Outbox::enqueue(&mut tx, &envelope).await?` in your `sqlx` transaction, then `spawn_relay(store, bus.into_dyn(), RelayConfig::from_env()?, clock, shutdown)`. Tests: `Memory::new(FakeClock::new(epoch))`, drive with `redeliver_all()`, assert `acks()`. Integration: `cargo test -p mbr-events-nats --features integration -- --ignored` (Docker).
