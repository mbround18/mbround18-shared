//! Conformance suite for `ConsumerLoop` on top of any `Publisher + Subscriber`.
//!
//! Every case wraps the bus in an [`AckRecorder`], runs a loop with a [`ScriptedHandler`], feeds
//! it envelopes and asserts the exact ack/nak/term sequence and dead-letter headers from
//! `contracts/consumer-loop.md`.

use std::sync::Arc;
use std::time::Duration;

use mbr_events_core::headers::{
    MBR_ATTEMPTS, MBR_ERROR, MBR_ERROR_DETAIL, MBR_ORIGINAL_SUBJECT, NATS_MSG_ID,
};
use mbr_events_core::subject::is_dead_letter;
use mbr_events_core::{
    ConsumerLoop, ConsumerSpec, Envelope, HeaderMap, Published, Publisher, Subscriber,
};
use mbr_health::Readiness;
use mbr_testkit::FakeClock;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ack_recorder::{Ack, AckRecorder};
use crate::events::{OrderPlaced, Ping, STREAM};
use crate::publisher_suite::PublishedInspector;
use crate::scripted::{ScriptedHandler, Step};
use crate::subscriber_suite::Redeliver;
use crate::util::{unique_durable, unique_token};

/// Upper bound for a case to observe an ack.
const ACK_TIMEOUT: Duration = Duration::from_secs(10);

/// Run every consumer-loop case against `b`. `inspector` reads what was published (for
/// dead-letters); `redeliver` makes nak'd deliveries due again and supplies the backoff table.
///
/// # Panics
/// With the failing case's name.
pub async fn consumer_loop_suite<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    retry_retry_ack(b, clock, redeliver).await;
    permanent_dead_letters(b, clock, inspector, redeliver).await;
    retries_exhaust_max_deliver(b, clock, inspector, redeliver).await;
    panic_dead_letters(b, clock, inspector, redeliver).await;
    deserialize_failure_dead_letters(b, clock, inspector, redeliver).await;
    dead_letter_disabled_terms(b, clock, inspector, redeliver).await;
    shutdown_drains_in_flight_and_flips_readiness(b, clock, redeliver).await;
    concurrency_is_bounded(b, clock, redeliver).await;
}

struct Running<B: Publisher + Subscriber + Clone + Send + Sync + 'static> {
    bus: AckRecorder<B>,
    subject: String,
    shutdown: CancellationToken,
    task: tokio::task::JoinHandle<mbr_events_core::Result<()>>,
}

impl<B: Publisher + Subscriber + Clone + Send + Sync + 'static> Running<B> {
    async fn stop(self, case: &str) {
        self.shutdown.cancel();
        let joined = tokio::time::timeout(ACK_TIMEOUT, self.task)
            .await
            .unwrap_or_else(|_| panic!("{case}: run did not return after shutdown"));
        joined
            .unwrap_or_else(|e| panic!("{case}: run task panicked: {e}"))
            .unwrap_or_else(|e| panic!("{case}: run returned {e}"));
    }
}

fn spec_for(
    case: &str,
    subject: &str,
    redeliver: &impl Redeliver,
) -> mbr_events_core::consumer::ConsumerSpecBuilder {
    ConsumerSpec::builder(STREAM, unique_durable(case))
        .filter(subject.to_owned())
        .max_deliver(5)
        .ack_wait(redeliver.ack_wait())
        .backoff(redeliver.backoff())
        .expires(Duration::from_millis(200))
        .drain_timeout(Duration::from_secs(5))
}

/// Start a loop for `case` with `handler` on a fresh subject.
async fn start<B, H>(
    case: &str,
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
    handler: H,
    tweak: impl FnOnce(
        mbr_events_core::consumer::ConsumerSpecBuilder,
    ) -> mbr_events_core::consumer::ConsumerSpecBuilder,
    readiness: Option<Readiness>,
) -> Running<B>
where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
    H: mbr_events_core::Handler<OrderPlaced>,
{
    let subject = format!("tests.consume.{}", unique_token());
    let bus = AckRecorder::new(b.clone());
    let spec = tweak(spec_for(case, &subject, redeliver))
        .finish()
        .unwrap_or_else(|e| panic!("{case}: spec: {e}"));
    let shutdown = CancellationToken::new();
    let mut builder = ConsumerLoop::builder()
        .bus(bus.clone())
        .spec(spec)
        .handler(handler)
        .clock(Arc::new(clock.clone()))
        .system("test");
    if let Some(r) = readiness {
        builder = builder.readiness(r);
    }
    let loop_ = builder.finish();
    let token = shutdown.clone();
    let task = tokio::spawn(async move { loop_.run(token.cancelled()).await });
    // Give the loop a moment to subscribe so the first publish is not racing it.
    tokio::time::sleep(Duration::from_millis(50)).await;
    Running {
        bus,
        subject,
        shutdown,
        task,
    }
}

async fn publish<B: Publisher>(case: &str, b: &B, clock: &FakeClock, subject: &str) -> Uuid {
    let env = Envelope::new(
        clock,
        OrderPlaced {
            order_id: unique_token(),
            total_cents: 1,
        },
    )
    .with_subject(subject);
    b.publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{case}: publish: {e}"));
    env.id
}

async fn dead_letters_for(inspector: &impl PublishedInspector, id: Uuid) -> Vec<Published> {
    inspector
        .published()
        .await
        .into_iter()
        .filter(|p| p.envelope.id == id && is_dead_letter(&p.subject))
        .collect()
}

/// Poll until exactly one dead-letter for `id` is visible.
async fn one_dead_letter(case: &str, inspector: &impl PublishedInspector, id: Uuid) -> Published {
    let deadline = tokio::time::Instant::now() + ACK_TIMEOUT;
    loop {
        let found = dead_letters_for(inspector, id).await;
        match found.len() {
            1 => return found.into_iter().next().unwrap(),
            0 => {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "{case}: no dead-letter for {id}"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            n => panic!("{case}: {n} dead-letters for {id}"),
        }
    }
}

async fn retry_retry_ack<B>(b: &B, clock: &FakeClock, redeliver: &impl Redeliver)
where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "retry_retry_ack";
    let handler = ScriptedHandler::new([Step::Retry(None), Step::Retry(None), Step::Ack]);
    let run = start(CASE, b, clock, redeliver, handler.clone(), |s| s, None).await;
    let id = publish(CASE, b, clock, &run.subject).await;
    let backoff = redeliver.backoff();

    run.bus.wait_for(CASE, id, 1, ACK_TIMEOUT).await;
    redeliver.redeliver().await;
    run.bus.wait_for(CASE, id, 2, ACK_TIMEOUT).await;
    redeliver.redeliver().await;
    let acks = run.bus.wait_for(CASE, id, 3, ACK_TIMEOUT).await;
    assert_eq!(
        acks,
        vec![
            Ack::Nak(Some(backoff.delay(1))),
            Ack::Nak(Some(backoff.delay(2))),
            Ack::Ack
        ],
        "{CASE}"
    );
    let attempts: Vec<u32> = handler
        .calls()
        .into_iter()
        .filter(|(i, _)| *i == id)
        .map(|(_, a)| a)
        .collect();
    assert_eq!(
        attempts,
        vec![1, 2, 3],
        "{CASE}: attempts seen by the handler"
    );
    run.stop(CASE).await;
}

async fn permanent_dead_letters<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "permanent_dead_letters";
    let handler = ScriptedHandler::new([Step::Permanent("bad order")]);
    let run = start(CASE, b, clock, redeliver, handler, |s| s, None).await;
    let id = publish(CASE, b, clock, &run.subject).await;

    let acks = run.bus.wait_for(CASE, id, 1, ACK_TIMEOUT).await;
    assert_eq!(acks, vec![Ack::Term("permanent".into())], "{CASE}");
    let dead = one_dead_letter(CASE, inspector, id).await;
    assert_eq!(dead.subject, format!("{}.dead", run.subject), "{CASE}");
    assert_eq!(dead.headers.get(MBR_ERROR), Some("permanent"), "{CASE}");
    assert_eq!(
        dead.headers.get(MBR_ERROR_DETAIL),
        Some("bad order"),
        "{CASE}"
    );
    assert_eq!(dead.headers.get(MBR_ATTEMPTS), Some("1"), "{CASE}");
    assert_eq!(
        dead.headers.get(MBR_ORIGINAL_SUBJECT),
        Some(run.subject.as_str()),
        "{CASE}"
    );
    assert_eq!(
        dead.headers.get(NATS_MSG_ID),
        Some(format!("{id}.dead.1").as_str()),
        "{CASE}"
    );
    let original: Envelope<OrderPlaced> = dead.decode().unwrap_or_else(|e| panic!("{CASE}: {e}"));
    assert_eq!(original.id, id, "{CASE}: body is the original envelope");

    // Nothing more arrives after a term.
    redeliver.redeliver().await;
    tokio::time::sleep(redeliver.quiet()).await;
    assert_eq!(
        run.bus.acks_for(id).len(),
        1,
        "{CASE}: no redelivery after term"
    );
    run.stop(CASE).await;
}

async fn retries_exhaust_max_deliver<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "retries_exhaust_max_deliver";
    let handler = ScriptedHandler::new(vec![Step::Retry(None); 5]);
    let run = start(CASE, b, clock, redeliver, handler, |s| s, None).await;
    let id = publish(CASE, b, clock, &run.subject).await;
    let backoff = redeliver.backoff();

    for n in 1..=4 {
        run.bus.wait_for(CASE, id, n, ACK_TIMEOUT).await;
        redeliver.redeliver().await;
    }
    let acks = run.bus.wait_for(CASE, id, 5, ACK_TIMEOUT).await;
    assert_eq!(
        acks,
        vec![
            Ack::Nak(Some(backoff.delay(1))),
            Ack::Nak(Some(backoff.delay(2))),
            Ack::Nak(Some(backoff.delay(3))),
            Ack::Nak(Some(backoff.delay(4))),
            Ack::Term("max_deliver".into()),
        ],
        "{CASE}"
    );
    let dead = one_dead_letter(CASE, inspector, id).await;
    assert_eq!(dead.headers.get(MBR_ERROR), Some("max_deliver"), "{CASE}");
    assert_eq!(dead.headers.get(MBR_ATTEMPTS), Some("5"), "{CASE}");
    assert_eq!(
        dead.headers.get(NATS_MSG_ID),
        Some(format!("{id}.dead.5").as_str()),
        "{CASE}"
    );
    run.stop(CASE).await;
}

async fn panic_dead_letters<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "panic_dead_letters";
    let handler = ScriptedHandler::new([Step::Panic]);
    let run = start(CASE, b, clock, redeliver, handler, |s| s, None).await;
    let id = publish(CASE, b, clock, &run.subject).await;

    let acks = run.bus.wait_for(CASE, id, 1, ACK_TIMEOUT).await;
    assert_eq!(acks, vec![Ack::Term("panic".into())], "{CASE}");
    let dead = one_dead_letter(CASE, inspector, id).await;
    assert_eq!(dead.headers.get(MBR_ERROR), Some("panic"), "{CASE}");
    assert_eq!(
        dead.headers.get(MBR_ERROR_DETAIL),
        Some("scripted panic"),
        "{CASE}"
    );

    // The loop survived the panic: a second envelope is still processed (same script per id).
    let id2 = publish(CASE, b, clock, &run.subject).await;
    let acks2 = run.bus.wait_for(CASE, id2, 1, ACK_TIMEOUT).await;
    assert_eq!(
        acks2,
        vec![Ack::Term("panic".into())],
        "{CASE}: same script per id"
    );
    run.stop(CASE).await;
}

async fn deserialize_failure_dead_letters<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "deserialize_failure_dead_letters";
    let handler = ScriptedHandler::new([Step::Ack]);
    let run = start(CASE, b, clock, redeliver, handler.clone(), |s| s, None).await;

    // A valid envelope of the wrong type: `Ping` where the loop expects `OrderPlaced`.
    let wrong = Envelope::new(clock, Ping { seq: 1 }).with_subject(run.subject.clone());
    let raw = wrong.to_raw().unwrap();
    let id = raw.id;
    b.publish_raw(raw, HeaderMap::new())
        .await
        .unwrap_or_else(|e| panic!("{CASE}: publish: {e}"));

    let acks = run.bus.wait_for(CASE, id, 1, ACK_TIMEOUT).await;
    assert_eq!(acks, vec![Ack::Term("deserialize".into())], "{CASE}");
    assert_eq!(handler.call_count(), 0, "{CASE}: handler never ran");
    let dead = one_dead_letter(CASE, inspector, id).await;
    assert_eq!(dead.headers.get(MBR_ERROR), Some("deserialize"), "{CASE}");
    assert!(
        dead.headers
            .get(MBR_ERROR_DETAIL)
            .is_some_and(|d| d.starts_with("deserialize")),
        "{CASE}: detail {:?}",
        dead.headers.get(MBR_ERROR_DETAIL)
    );
    run.stop(CASE).await;
}

async fn dead_letter_disabled_terms<B>(
    b: &B,
    clock: &FakeClock,
    inspector: &impl PublishedInspector,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "dead_letter_disabled_terms";
    let handler = ScriptedHandler::new([Step::Permanent("nope")]);
    let run = start(
        CASE,
        b,
        clock,
        redeliver,
        handler,
        |s| s.dead_letter(false),
        None,
    )
    .await;
    let id = publish(CASE, b, clock, &run.subject).await;

    let acks = run.bus.wait_for(CASE, id, 1, ACK_TIMEOUT).await;
    assert_eq!(acks, vec![Ack::Term("permanent".into())], "{CASE}");
    tokio::time::sleep(redeliver.quiet()).await;
    assert!(
        dead_letters_for(inspector, id).await.is_empty(),
        "{CASE}: no dead-letter when disabled"
    );
    run.stop(CASE).await;
}

async fn shutdown_drains_in_flight_and_flips_readiness<B>(
    b: &B,
    clock: &FakeClock,
    redeliver: &impl Redeliver,
) where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "shutdown_drains_in_flight_and_flips_readiness";
    let gate = Arc::new(Notify::new());
    let handler = ScriptedHandler::new([Step::Block(Arc::clone(&gate))]);
    let durable = unique_durable(CASE);
    let flag: &'static str = Box::leak(format!("consumer:{durable}").into_boxed_str());
    let readiness = Readiness::flags(&[flag]);
    assert!(!readiness.get(flag), "{CASE}: flag starts false");

    let subject = format!("tests.consume.{}", unique_token());
    let bus = AckRecorder::new(b.clone());
    let spec = ConsumerSpec::builder(STREAM, durable)
        .filter(subject.clone())
        .ack_wait(redeliver.ack_wait())
        .backoff(redeliver.backoff())
        .expires(Duration::from_millis(200))
        .drain_timeout(Duration::from_secs(5))
        .finish()
        .unwrap();
    let shutdown = CancellationToken::new();
    let loop_ = ConsumerLoop::builder()
        .bus(bus.clone())
        .spec(spec)
        .handler::<OrderPlaced, _>(handler)
        .readiness(readiness.clone())
        .clock(Arc::new(clock.clone()))
        .finish();
    let token = shutdown.clone();
    let task = tokio::spawn(async move { loop_.run(token.cancelled()).await });

    let deadline = tokio::time::Instant::now() + ACK_TIMEOUT;
    while !readiness.get(flag) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{CASE}: flag never became true"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let id = publish(CASE, b, clock, &subject).await;
    // Let the handler start and block.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(bus.acks_for(id).is_empty(), "{CASE}: handler is blocked");

    shutdown.cancel();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !task.is_finished(),
        "{CASE}: run waits for the in-flight handler"
    );
    assert!(!readiness.get(flag), "{CASE}: flag false during drain");
    gate.notify_waiters();
    gate.notify_one();
    let joined = tokio::time::timeout(ACK_TIMEOUT, task)
        .await
        .unwrap_or_else(|_| panic!("{CASE}: run did not return"));
    joined
        .unwrap()
        .unwrap_or_else(|e| panic!("{CASE}: run returned {e}"));
    assert_eq!(
        bus.acks_for(id),
        vec![Ack::Ack],
        "{CASE}: drained handler acked"
    );
    assert!(!readiness.get(flag), "{CASE}: flag false after run");
}

async fn concurrency_is_bounded<B>(b: &B, clock: &FakeClock, redeliver: &impl Redeliver)
where
    B: Publisher + Subscriber + Clone + Send + Sync + 'static,
{
    const CASE: &str = "concurrency_is_bounded";
    let gate = Arc::new(Notify::new());
    let handler = ScriptedHandler::new([Step::Block(Arc::clone(&gate))]);
    let run = start(
        CASE,
        b,
        clock,
        redeliver,
        handler.clone(),
        |s| s.concurrency(2),
        None,
    )
    .await;
    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(publish(CASE, b, clock, &run.subject).await);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        handler.call_count(),
        2,
        "{CASE}: only `concurrency` handlers run at once"
    );
    // Release everything: `notify_waiters` wakes the two blocked handlers; the next two block
    // and are released by the second call.
    gate.notify_waiters();
    tokio::time::sleep(Duration::from_millis(300)).await;
    gate.notify_waiters();
    for id in &ids {
        let acks = run.bus.wait_for(CASE, *id, 1, ACK_TIMEOUT).await;
        assert_eq!(acks, vec![Ack::Ack], "{CASE}");
    }
    assert_eq!(handler.call_count(), 4, "{CASE}");
    run.stop(CASE).await;
}
