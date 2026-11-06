//! Conformance suite for the `Subscriber` port (with `Publisher` to feed it).

use std::time::Duration;

use bytes::Bytes;
use mbr_events_core::{
    Backoff, Envelope, EventsError, Publisher, RawEnvelope, SubscribeSpec, Subscriber,
};
use mbr_testkit::FakeClock;

use crate::events::{OrderPlaced, Ping, STREAM};
use crate::util::{expect_quiet, next_within, unique_durable, unique_token};

/// How the suite forces redelivery of unacknowledged (or nak'd) deliveries.
pub trait Redeliver: Send + Sync {
    /// Make every pending delivery due again (Memory: `redeliver_all`; NATS: wait `ack_wait`).
    fn redeliver(&self) -> impl Future<Output = ()> + Send;

    /// How long to wait before concluding nothing more will be delivered. `ZERO` polls once,
    /// right for adapters without background tasks.
    fn quiet(&self) -> Duration {
        Duration::ZERO
    }

    /// The `ack_wait` the suite should configure (NATS tests keep it short).
    fn ack_wait(&self) -> Duration {
        Duration::from_secs(30)
    }

    /// The retry table the consumer-loop suite configures. Memory never sleeps, so the
    /// contract's `[1s, 5s, 30s]` is fine; NATS honours nak delays for real and keeps them short.
    fn backoff(&self) -> Backoff {
        Backoff::new([
            Duration::from_secs(1),
            Duration::from_secs(5),
            Duration::from_secs(30),
        ])
        .expect("non-empty")
    }
}

/// Run every subscriber case against `b`.
///
/// # Panics
/// With the failing case's name.
pub async fn subscriber_suite<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    filter_subjects_wildcards(b, clock, redeliver).await;
    attempt_increments_on_redelivery(b, clock, redeliver).await;
    acked_message_not_redelivered(b, clock, redeliver).await;
    nak_redelivers_with_attempt_plus_one(b, clock, redeliver).await;
    term_stops_redelivery(b, clock, redeliver).await;
    max_deliver_stops_redelivery(b, clock, redeliver).await;
    deserialize_failure_yields_raw_delivery(b, clock, redeliver).await;
    durable_resumes_after_resubscribe(b, clock, redeliver).await;
    replay_from_start(b, clock, redeliver).await;
}

fn spec(case: &str, redeliver: &impl Redeliver) -> SubscribeSpec {
    SubscribeSpec::new(STREAM, unique_durable(case))
        .ack_wait(redeliver.ack_wait())
        .expires(Duration::from_millis(200))
}

async fn filter_subjects_wildcards<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "filter_subjects_wildcards";
    let tok = unique_token();
    let mut s = b
        .subscribe::<OrderPlaced>(spec(CASE, redeliver).filter(format!("tests.{tok}.orders.*")))
        .await
        .unwrap_or_else(|e| panic!("{CASE}: subscribe: {e}"));
    let ping = Envelope::new(clock, Ping { seq: 1 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&ping).await.unwrap();
    let placed = Envelope::new(
        clock,
        OrderPlaced {
            order_id: "a".into(),
            total_cents: 1,
        },
    )
    .with_subject(format!("tests.{tok}.orders.placed"));
    b.publish(&placed).await.unwrap();
    let cancelled = Envelope::new(
        clock,
        OrderPlaced {
            order_id: "b".into(),
            total_cents: 2,
        },
    )
    .with_subject(format!("tests.{tok}.orders.cancelled"));
    b.publish(&cancelled).await.unwrap();
    let deep = Envelope::new(
        clock,
        OrderPlaced {
            order_id: "c".into(),
            total_cents: 3,
        },
    )
    .with_subject(format!("tests.{tok}.orders.deep.er"));
    b.publish(&deep).await.unwrap();

    let d1 = next_within(CASE, &mut s).await;
    let d2 = next_within(CASE, &mut s).await;
    let mut ids = [d1.raw.id, d2.raw.id];
    ids.sort();
    let mut want = [placed.id, cancelled.id];
    want.sort();
    assert_eq!(ids, want, "{CASE}: wrong set of deliveries");
    assert_eq!(
        d1.envelope.as_ref().unwrap().subject,
        format!("tests.{tok}.orders.placed"),
        "{CASE}: order"
    );
    assert_eq!(d1.attempt, 1, "{CASE}: first attempt");
    d1.ack.ack().await.unwrap();
    d2.ack.ack().await.unwrap();
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}

async fn attempt_increments_on_redelivery<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "attempt_increments_on_redelivery";
    let tok = unique_token();
    let mut s = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(format!("tests.{tok}.ping")))
        .await
        .unwrap();
    let env = Envelope::new(clock, Ping { seq: 1 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&env).await.unwrap();
    let first = next_within(CASE, &mut s).await;
    assert_eq!(first.attempt, 1, "{CASE}");
    // Neither acked nor nak'd: the ack deadline passes.
    redeliver.redeliver().await;
    let second = next_within(CASE, &mut s).await;
    assert_eq!(second.raw.id, env.id, "{CASE}: same message");
    assert_eq!(second.attempt, 2, "{CASE}: attempt");
    assert_eq!(
        second.envelope.unwrap().payload,
        Ping { seq: 1 },
        "{CASE}: payload intact"
    );
    second.ack.ack().await.unwrap();
}

async fn acked_message_not_redelivered<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "acked_message_not_redelivered";
    let tok = unique_token();
    let mut s = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(format!("tests.{tok}.ping")))
        .await
        .unwrap();
    let env = Envelope::new(clock, Ping { seq: 1 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&env).await.unwrap();
    let d = next_within(CASE, &mut s).await;
    d.ack.ack().await.unwrap();
    assert!(
        matches!(d.ack.ack().await, Err(EventsError::Other(_))),
        "{CASE}: double ack must fail"
    );
    redeliver.redeliver().await;
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}

async fn nak_redelivers_with_attempt_plus_one<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "nak_redelivers_with_attempt_plus_one";
    let tok = unique_token();
    let mut s = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(format!("tests.{tok}.ping")))
        .await
        .unwrap();
    let env = Envelope::new(clock, Ping { seq: 9 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&env).await.unwrap();
    let d = next_within(CASE, &mut s).await;
    d.ack.nak(None).await.unwrap();
    redeliver.redeliver().await;
    let d2 = next_within(CASE, &mut s).await;
    assert_eq!((d2.raw.id, d2.attempt), (env.id, 2), "{CASE}");
    d2.ack.nak(Some(Duration::from_millis(1))).await.unwrap();
    redeliver.redeliver().await;
    let d3 = next_within(CASE, &mut s).await;
    assert_eq!(
        (d3.raw.id, d3.attempt),
        (env.id, 3),
        "{CASE}: nak with delay"
    );
    d3.ack.ack().await.unwrap();
}

async fn term_stops_redelivery<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "term_stops_redelivery";
    let tok = unique_token();
    let mut s = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(format!("tests.{tok}.ping")))
        .await
        .unwrap();
    let env = Envelope::new(clock, Ping { seq: 1 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&env).await.unwrap();
    let d = next_within(CASE, &mut s).await;
    d.ack.term("poison").await.unwrap();
    redeliver.redeliver().await;
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}

async fn max_deliver_stops_redelivery<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "max_deliver_stops_redelivery";
    let tok = unique_token();
    let mut s = b
        .subscribe::<Ping>(
            spec(CASE, redeliver)
                .filter(format!("tests.{tok}.ping"))
                .max_deliver(2),
        )
        .await
        .unwrap();
    let env = Envelope::new(clock, Ping { seq: 1 }).with_subject(format!("tests.{tok}.ping"));
    b.publish(&env).await.unwrap();
    let d = next_within(CASE, &mut s).await;
    assert_eq!(d.attempt, 1, "{CASE}");
    d.ack.nak(None).await.unwrap();
    redeliver.redeliver().await;
    let d = next_within(CASE, &mut s).await;
    assert_eq!(d.attempt, 2, "{CASE}");
    d.ack.nak(None).await.unwrap();
    redeliver.redeliver().await;
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}

async fn deserialize_failure_yields_raw_delivery<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "deserialize_failure_yields_raw_delivery";
    let tok = unique_token();
    let subject = format!("tests.{tok}.ping");
    let mut s = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(subject.clone()))
        .await
        .unwrap();
    // A valid envelope whose payload is not a Ping.
    let wrong = Envelope::new(
        clock,
        OrderPlaced {
            order_id: "x".into(),
            total_cents: 1,
        },
    )
    .with_subject(subject.clone());
    let raw = wrong.to_raw().unwrap();
    let headers = raw.headers();
    b.publish_raw(raw.clone(), headers).await.unwrap();
    let d = next_within(CASE, &mut s).await;
    assert!(
        matches!(d.envelope, Err(EventsError::Deserialize(_))),
        "{CASE}: expected Deserialize, got {:?}",
        d.envelope
    );
    assert_eq!(d.raw.id, wrong.id, "{CASE}: raw id");
    assert_eq!(d.raw.subject, subject, "{CASE}: raw subject");
    assert_eq!(d.raw.body, raw.body, "{CASE}: raw body preserved");
    assert_eq!(d.attempt, 1, "{CASE}");
    d.ack.term("deserialize").await.unwrap();

    // Not even an envelope: the subscriber must still surface it rather than drop it.
    let mut s2 = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(format!("tests.{tok}.garbage")))
        .await
        .unwrap();
    let garbage = RawEnvelope {
        id: uuid::Uuid::new_v4(),
        subject: format!("tests.{tok}.garbage"),
        schema_version: 1,
        correlation_id: None,
        body: Bytes::from_static(b"not json"),
    };
    let headers = garbage.headers();
    b.publish_raw(garbage.clone(), headers).await.unwrap();
    let d = next_within(CASE, &mut s2).await;
    assert!(
        matches!(d.envelope, Err(EventsError::Deserialize(_))),
        "{CASE}: garbage"
    );
    assert_eq!(d.raw.body, garbage.body, "{CASE}: garbage body preserved");
    assert_eq!(d.raw.id, garbage.id, "{CASE}: id recovered from the header");
    d.ack.term("deserialize").await.unwrap();
}

async fn durable_resumes_after_resubscribe<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "durable_resumes_after_resubscribe";
    let tok = unique_token();
    let subject = format!("tests.{tok}.ping");
    let sp = spec(CASE, redeliver).filter(subject.clone());
    let mut s = b.subscribe::<Ping>(sp.clone()).await.unwrap();
    for seq in 1..=2 {
        b.publish(&Envelope::new(clock, Ping { seq }).with_subject(subject.clone()))
            .await
            .unwrap();
    }
    let d1 = next_within(CASE, &mut s).await;
    assert_eq!(d1.envelope.as_ref().unwrap().payload.seq, 1, "{CASE}");
    d1.ack.ack().await.unwrap();
    // Receive 2 without acking; drop the subscription.
    let d2 = next_within(CASE, &mut s).await;
    assert_eq!(d2.envelope.as_ref().unwrap().payload.seq, 2, "{CASE}");
    drop(d2);
    drop(s);
    b.publish(&Envelope::new(clock, Ping { seq: 3 }).with_subject(subject.clone()))
        .await
        .unwrap();
    let mut s = b.subscribe::<Ping>(sp).await.unwrap();
    // The new message arrives on resubscribe; the unacked one comes back once its ack deadline
    // passes. Ack each as it arrives so the deadline pass redelivers nothing else.
    let a = next_within(CASE, &mut s).await;
    a.ack.ack().await.unwrap();
    redeliver.redeliver().await;
    let b2 = next_within(CASE, &mut s).await;
    b2.ack.ack().await.unwrap();
    let mut seqs = [
        a.envelope.as_ref().unwrap().payload.seq,
        b2.envelope.as_ref().unwrap().payload.seq,
    ];
    seqs.sort_unstable();
    assert_eq!(
        seqs,
        [2, 3],
        "{CASE}: resumed durable delivers unacked 2 and new 3"
    );
    assert!(
        a.attempt + b2.attempt >= 3,
        "{CASE}: the unacked message must come back as attempt 2"
    );
    redeliver.redeliver().await;
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}

async fn replay_from_start<B: Publisher + Subscriber>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) {
    const CASE: &str = "replay_from_start";
    let tok = unique_token();
    let subject = format!("tests.{tok}.ping");
    let old = Envelope::new(clock, Ping { seq: 100 }).with_subject(subject.clone());
    b.publish(&old).await.unwrap();
    // Default policy: only new messages.
    let mut fresh = b
        .subscribe::<Ping>(spec(CASE, redeliver).filter(subject.clone()))
        .await
        .unwrap();
    expect_quiet(CASE, &mut fresh, redeliver.quiet()).await;
    drop(fresh);
    let mut s = b
        .subscribe::<Ping>(
            spec(CASE, redeliver)
                .filter(subject.clone())
                .replay_from_start(true),
        )
        .await
        .unwrap();
    let d = next_within(CASE, &mut s).await;
    assert_eq!(d.raw.id, old.id, "{CASE}: replayed the earlier message");
    assert_eq!(d.attempt, 1, "{CASE}");
    d.ack.ack().await.unwrap();
    expect_quiet(CASE, &mut s, redeliver.quiet()).await;
}
