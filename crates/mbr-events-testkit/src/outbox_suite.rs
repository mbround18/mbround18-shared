//! `outbox_suite`: the behaviour every transactional outbox must show, driven through an
//! [`OutboxDriver`] so the suite stays independent of the SQL adapter.

use std::future::Future;
use std::time::{Duration, SystemTime};

use mbr_events_core::{Envelope, Event, Memory};
use mbr_testkit::{Clock as _, FakeClock};
use uuid::Uuid;

use crate::capture::tracing_capture;
use crate::events::{OrderPlaced, Ping};
use crate::util::{published_with_id, unique_token};

/// What one relay pass reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayOutcome {
    /// Rows published and marked sent.
    pub sent: u64,
    /// Rows that reached the attempt limit in this pass.
    pub failed: u64,
    /// Pending rows after the pass.
    pub remaining: u64,
}

/// A row as the suite inspects it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowState {
    /// `"pending"`, `"sent"` or `"failed"`.
    pub state: &'static str,
    /// Publish attempts recorded so far.
    pub attempts: u32,
    /// Last recorded publish error.
    pub last_error: Option<String>,
    /// Earliest next attempt.
    pub next_attempt_at: SystemTime,
}

/// The adapter hooks the suite drives. The driver publishes to the `Memory` bus the suite is
/// given and stamps time from the suite's `FakeClock`.
pub trait OutboxDriver: Send + Sync {
    /// Enqueue `env` inside a fresh transaction, then commit (`true`) or roll back (`false`).
    fn enqueue<T: Event>(
        &self,
        env: &Envelope<T>,
        commit: bool,
    ) -> impl Future<Output = Uuid> + Send;

    /// One relay pass with these limits (other settings at their defaults).
    fn relay_once(
        &self,
        batch_size: u32,
        max_attempts: u32,
    ) -> impl Future<Output = RelayOutcome> + Send;

    /// Pending rows in the table.
    fn pending(&self) -> impl Future<Output = u64> + Send;

    /// Inspect one row.
    fn row(&self, id: Uuid) -> impl Future<Output = RowState> + Send;
}

/// Run every outbox case against `d`, publishing into `bus`.
///
/// # Panics
/// With the failing case's name.
pub async fn outbox_suite<D: OutboxDriver>(d: &D, bus: &Memory, clock: &FakeClock) {
    rollback_publishes_nothing(d, bus, clock).await;
    failing_publisher_leaves_pending(d, bus, clock).await;
    relay_once_sends_all_and_bus_has_each_once(d, bus, clock).await;
    batch_size_respected(d, clock).await;
    two_relays_never_double_send(d, bus, clock).await;
    max_attempts_marks_failed_and_logs_id_not_payload(d, bus, clock).await;
}

async fn drain<D: OutboxDriver>(case: &str, d: &D) -> u64 {
    let mut sent = 0;
    for _ in 0..64 {
        let r = d.relay_once(1000, 10).await;
        sent += r.sent;
        if r.remaining == 0 {
            return sent;
        }
    }
    panic!("{case}: table did not drain");
}

async fn rollback_publishes_nothing<D: OutboxDriver>(d: &D, bus: &Memory, clock: &FakeClock) {
    const CASE: &str = "rollback_publishes_nothing";
    let before = d.pending().await;
    let env = Envelope::new(clock, Ping { seq: 1 });
    let id = d.enqueue(&env, false).await;
    assert_eq!(
        d.pending().await,
        before,
        "{CASE}: rolled-back row is visible"
    );
    let r = d.relay_once(100, 10).await;
    assert_eq!(r.sent, 0, "{CASE}: relay sent a rolled-back row");
    assert!(
        published_with_id(&bus.published(), id).is_empty(),
        "{CASE}: bus received a rolled-back row"
    );
}

async fn failing_publisher_leaves_pending<D: OutboxDriver>(d: &D, bus: &Memory, clock: &FakeClock) {
    const CASE: &str = "failing_publisher_leaves_pending";
    let env = Envelope::new(clock, Ping { seq: 2 });
    let id = d.enqueue(&env, true).await;
    bus.set_failing(true);
    let r = d.relay_once(100, 10).await;
    bus.set_failing(false);
    assert_eq!((r.sent, r.failed), (0, 0), "{CASE}: {r:?}");
    assert!(r.remaining >= 1, "{CASE}: remaining {}", r.remaining);
    let row = d.row(id).await;
    assert_eq!(row.state, "pending", "{CASE}: {row:?}");
    assert_eq!(row.attempts, 1, "{CASE}: {row:?}");
    assert!(row.last_error.is_some(), "{CASE}: last_error unset");
    assert!(
        row.next_attempt_at > clock.now(),
        "{CASE}: no backoff applied: {row:?}"
    );
    // Not due yet: the row is skipped.
    let r = d.relay_once(100, 10).await;
    assert_eq!(r.sent, 0, "{CASE}: retried before next_attempt_at");
    assert!(
        published_with_id(&bus.published(), id).is_empty(),
        "{CASE}: failed publish still landed"
    );
    // Default backoff after one attempt is 1s.
    clock.advance(Duration::from_secs(2));
    let r = d.relay_once(100, 10).await;
    assert_eq!(r.sent, 1, "{CASE}: retry did not send: {r:?}");
    assert_eq!(d.row(id).await.state, "sent", "{CASE}");
    assert_eq!(
        published_with_id(&bus.published(), id).len(),
        1,
        "{CASE}: expected exactly one publish"
    );
}

async fn relay_once_sends_all_and_bus_has_each_once<D: OutboxDriver>(
    d: &D,
    bus: &Memory,
    clock: &FakeClock,
) {
    const CASE: &str = "relay_once_sends_all_and_bus_has_each_once";
    let mut ids = Vec::new();
    for seq in 10..15 {
        ids.push(d.enqueue(&Envelope::new(clock, Ping { seq }), true).await);
    }
    let r = d.relay_once(100, 10).await;
    assert_eq!(r.sent, 5, "{CASE}: {r:?}");
    assert_eq!(r.remaining, 0, "{CASE}: {r:?}");
    let published = bus.published();
    for id in ids {
        let got = published_with_id(&published, id);
        assert_eq!(
            got.len(),
            1,
            "{CASE}: id {id} published {} times",
            got.len()
        );
        assert_eq!(got[0].subject, Ping::SUBJECT, "{CASE}: subject");
        assert_eq!(
            got[0].headers.get("Nats-Msg-Id"),
            Some(id.to_string().as_str()),
            "{CASE}: Nats-Msg-Id header"
        );
    }
}

async fn batch_size_respected<D: OutboxDriver>(d: &D, clock: &FakeClock) {
    const CASE: &str = "batch_size_respected";
    for seq in 20..27 {
        d.enqueue(&Envelope::new(clock, Ping { seq }), true).await;
    }
    let r = d.relay_once(3, 10).await;
    assert_eq!((r.sent, r.remaining), (3, 4), "{CASE}: first pass {r:?}");
    let r = d.relay_once(3, 10).await;
    assert_eq!((r.sent, r.remaining), (3, 1), "{CASE}: second pass {r:?}");
    let r = d.relay_once(3, 10).await;
    assert_eq!((r.sent, r.remaining), (1, 0), "{CASE}: third pass {r:?}");
}

async fn two_relays_never_double_send<D: OutboxDriver>(d: &D, bus: &Memory, clock: &FakeClock) {
    const CASE: &str = "two_relays_never_double_send";
    const ROWS: u64 = 1000;
    let mut ids = Vec::with_capacity(1000);
    for seq in 1000..1000 + ROWS {
        ids.push(d.enqueue(&Envelope::new(clock, Ping { seq }), true).await);
    }
    let relay = |label: &'static str| async move {
        let mut sent = 0;
        let mut passes = 0;
        loop {
            let r = d.relay_once(100, 10).await;
            sent += r.sent;
            passes += 1;
            if r.remaining == 0 && r.sent == 0 {
                return (label, sent, passes);
            }
            assert!(passes < 200, "{CASE}: {label} did not converge");
        }
    };
    let (a, b) = tokio::join!(relay("a"), relay("b"));
    assert_eq!(a.1 + b.1, ROWS, "{CASE}: total sent {a:?} {b:?}");
    let published = bus.published();
    for id in ids {
        assert_eq!(
            published_with_id(&published, id).len(),
            1,
            "{CASE}: id {id} published more than once"
        );
    }
}

async fn max_attempts_marks_failed_and_logs_id_not_payload<D: OutboxDriver>(
    d: &D,
    bus: &Memory,
    clock: &FakeClock,
) {
    const CASE: &str = "max_attempts_marks_failed_and_logs_id_not_payload";
    let token = unique_token();
    let env = Envelope::new(
        clock,
        OrderPlaced {
            order_id: token.clone(),
            total_cents: 1,
        },
    );
    let id = d.enqueue(&env, true).await;
    let cap = tracing_capture();
    bus.set_failing(true);
    let r = d.relay_once(100, 1).await;
    bus.set_failing(false);
    assert_eq!((r.sent, r.failed), (0, 1), "{CASE}: {r:?}");
    let row = d.row(id).await;
    assert_eq!(row.state, "failed", "{CASE}: {row:?}");
    assert_eq!(row.attempts, 1, "{CASE}: {row:?}");
    assert!(
        !cap.events_containing(&id.to_string()).is_empty(),
        "{CASE}: no log line names the failed id"
    );
    cap.assert_absent(&token);
    drop(cap);
    // A failed row is terminal: later passes leave it alone.
    let r = d.relay_once(100, 1).await;
    assert_eq!(r.sent, 0, "{CASE}: failed row was retried");
    assert!(
        published_with_id(&bus.published(), id).is_empty(),
        "{CASE}: failed row reached the bus"
    );
    let _ = drain(CASE, d).await;
}
