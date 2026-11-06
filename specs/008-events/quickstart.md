# Quickstart: Events

```toml
mbr-events-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["mem"] }
mbr-events-nats = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["mem"] }
```

```rust
#[derive(Serialize, Deserialize)] struct OrderPlaced { order_id: String }
impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }

let clock: Arc<dyn Clock> = Arc::new(SystemClock);
let bus = Bus::from_env(clock.clone()).await?;                  // NATS_URL set -> NatsBus (TLS required); unset in debug -> Memory + warn
if let Bus::Nats(n) = &bus {
    n.ensure_stream(&StreamSpec::new("ORDERS", ["orders.>"])).await?;
    checks = checks.hard("nats", n.connection().clone());       // ConnectionManager implements HealthCheck
}
let readiness = Readiness::flags(&["consumer:orders-mailer"]);

bus.publish(&Envelope::new(clock.as_ref(), OrderPlaced { order_id: "o-1".into() })).await?;

ConsumerLoop::builder().bus(bus.clone())
    .spec(ConsumerSpec::builder("ORDERS", "orders-mailer").filter("orders.placed").from_env().finish()?)
    .handler(|env: Envelope<OrderPlaced>, _ctx| async move { send_mail(&env.payload).await.map(|_| Outcome::Ack).map_err(|e| HandlerError::Retry(e.into())) })
    .readiness(readiness.clone())
    .finish().run(shutdown.cancelled()).await?;
```

Outbox: copy `crates/mbr-events-outbox/migrations/0001_mbr_outbox.sql` into your migrations, `Outbox::enqueue(&mut tx, &envelope).await?` in your `sqlx` transaction, then `let (relay, waker) = spawn_relay(pool, boxed_publisher(bus), RelayConfig::from_env()?, clock, shutdown);` and `waker.wake()` after commit. Tests: `Memory::new(FakeClock::epoch())`, drive with `redeliver_all()`, assert `acks()`. Integration: `make integration-events` (Docker).

Validated against `apps/example-service` (2026-11-06) with a TLS-only `nats:2-alpine` behind a private CA (`NATS_URL=tls://localhost:14222`, `NATS_TLS_CA_FILE=ca.crt`, no danger flag): startup logs `nats connected` and `creating jetstream stream stream=ORDERS`, `/readyz` reports `nats: up`, `POST /orders` answers `202 {"id": …, "duplicate": false}` and the mailer's `events.consume` span handles that id. Two things the run surfaced: a self-signed certificate used directly as the server cert is rejected by rustls (`CaUsedAsEndEntity`), so mint a CA and a leaf; and a tree that also carries reqwest (`aws-lc-rs`) needs `ring` installed before the first handshake, which `ConnectionManager::connect` now does.
