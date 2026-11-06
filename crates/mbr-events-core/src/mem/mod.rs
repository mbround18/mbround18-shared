//! `Memory`: an in-process bus with the same observable semantics as `JetStream`, driven
//! entirely by test calls (no background tasks, no timers).

mod redelivery;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::future::BoxFuture;
use mbr_testkit::Clock;

use crate::delivery::{AckHandle, Acker, RawDelivery};
use crate::event::RawEnvelope;
use crate::headers::{HeaderMap, NATS_MSG_ID};
use crate::ports::{Published, Publisher, RawDeliveries, Receipt, SubscribeSpec, Subscriber};
use crate::{EventsError, Result, subject};

pub use redelivery::{AckEvent, AckKind};

/// Default de-duplication window (matches the `StreamSpec` default).
pub const DEFAULT_DUPLICATE_WINDOW: Duration = Duration::from_secs(120);

/// In-memory bus. Cheap to clone; clones share state.
#[derive(Clone)]
pub struct Memory {
    inner: Arc<Mutex<Inner>>,
    clock: Arc<dyn Clock>,
}

pub(super) struct Inner {
    me: Weak<Mutex<Self>>,
    log: Vec<Published>,
    dedupe: HashMap<String, SystemTime>,
    duplicate_window: Duration,
    failing: bool,
    fail_next: u32,
    acks: Vec<AckEvent>,
    durables: HashMap<String, Durable>,
    drained: bool,
}

pub(super) struct Durable {
    cursor: usize,
    filters: Vec<String>,
    pub(super) max_deliver: u32,
    pub(super) ack_wait: Duration,
    tx: Option<mpsc::UnboundedSender<RawDelivery>>,
    pub(super) pending: HashMap<uuid::Uuid, Pending>,
    terminated: HashSet<uuid::Uuid>,
}

pub(super) struct Pending {
    pub(super) log_index: usize,
    pub(super) attempt: u32,
    pub(super) due: SystemTime,
}

impl Memory {
    /// A bus stamping ids and de-duplication from `clock`.
    pub fn new(clock: impl Clock + 'static) -> Self {
        let inner = Arc::new_cyclic(|me| {
            Mutex::new(Inner {
                me: me.clone(),
                log: Vec::new(),
                dedupe: HashMap::new(),
                duplicate_window: DEFAULT_DUPLICATE_WINDOW,
                failing: false,
                fail_next: 0,
                acks: Vec::new(),
                durables: HashMap::new(),
                drained: false,
            })
        });
        Self {
            inner,
            clock: Arc::new(clock),
        }
    }

    /// Change the de-duplication window (default 120 s of clock time).
    #[must_use]
    pub fn with_duplicate_window(self, window: Duration) -> Self {
        self.lock().duplicate_window = window;
        self
    }

    /// The clock this bus was built with.
    #[must_use]
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// Everything published (and not de-duplicated), oldest first.
    #[must_use]
    pub fn published(&self) -> Vec<Published> {
        self.lock().log.clone()
    }

    /// Published messages whose subject matches `pattern` (NATS wildcards).
    #[must_use]
    pub fn published_matching(&self, pattern: &str) -> Vec<Published> {
        self.lock()
            .log
            .iter()
            .filter(|p| subject::matches(pattern, &p.subject))
            .cloned()
            .collect()
    }

    /// Published messages on a dead-letter subject (`<subject>.dead`).
    #[must_use]
    pub fn dead_letters(&self) -> Vec<Published> {
        self.lock()
            .log
            .iter()
            .filter(|p| subject::is_dead_letter(&p.subject))
            .cloned()
            .collect()
    }

    /// Every ack, nak, term and progress call, in order.
    #[must_use]
    pub fn acks(&self) -> Vec<AckEvent> {
        self.lock().acks.clone()
    }

    /// Make every publish fail with `Unavailable` until called with `false`.
    pub fn set_failing(&self, failing: bool) {
        self.lock().failing = failing;
    }

    /// Make the next `n` publishes fail with `Unavailable`.
    pub fn fail_next(&self, n: u32) {
        self.lock().fail_next = n;
    }

    /// Number of delivered, unacknowledged messages across every durable.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.lock().durables.values().map(|d| d.pending.len()).sum()
    }

    /// Redeliver every pending message whose ack deadline (or nak delay) has passed on `clock`.
    pub fn redeliver_due(&self, clock: &(impl Clock + ?Sized)) {
        let now = clock.now();
        self.lock().redeliver(now, |p| p.due <= now);
    }

    /// Redeliver every pending message regardless of deadline.
    pub fn redeliver_all(&self) {
        let now = self.clock.now();
        self.lock().redeliver(now, |_| true);
    }

    /// End every subscription stream. Later publishes still record.
    pub fn drain(&self) {
        let mut g = self.lock();
        g.drained = true;
        for d in g.durables.values_mut() {
            d.tx = None;
        }
    }

    /// Forget every published message, ack record, de-duplication entry and pending delivery.
    /// Open subscriptions rewind to the (now empty) log.
    pub fn clear(&self) {
        let mut g = self.lock();
        g.log.clear();
        g.dedupe.clear();
        g.acks.clear();
        for d in g.durables.values_mut() {
            d.cursor = 0;
            d.pending.clear();
            d.terminated.clear();
        }
    }

    fn publish_inner(&self, raw: RawEnvelope, headers: HeaderMap) -> Result<Receipt> {
        raw.validate()?;
        let now = self.clock.now();
        let mut g = self.lock();
        if g.failing {
            return Err(EventsError::unavailable("memory bus set failing"));
        }
        if g.fail_next > 0 {
            g.fail_next -= 1;
            return Err(EventsError::unavailable("memory bus failing next publish"));
        }
        let mut headers = headers;
        if !headers.contains_key(NATS_MSG_ID) {
            headers.insert(NATS_MSG_ID, raw.id.to_string());
        }
        let msg_id = headers.get(NATS_MSG_ID).unwrap_or_default().to_owned();
        let window = g.duplicate_window;
        g.dedupe
            .retain(|_, at| now.duration_since(*at).unwrap_or_default() <= window);
        if g.dedupe.contains_key(&msg_id) {
            return Ok(Receipt {
                id: raw.id,
                stream: Some("memory".into()),
                sequence: None,
                duplicate: true,
            });
        }
        g.dedupe.insert(msg_id, now);
        let published = Published::new(raw, headers);
        let id = published.envelope.id;
        g.log.push(published);
        let index = g.log.len() - 1;
        g.fan_out(index, now);
        drop(g);
        Ok(Receipt {
            id,
            stream: Some("memory".into()),
            sequence: Some(index as u64 + 1),
            duplicate: false,
        })
    }

    fn subscribe_inner(&self, spec: &SubscribeSpec) -> Result<RawDeliveries> {
        spec.validate()?;
        let now = self.clock.now();
        let (tx, rx) = mpsc::unbounded();
        let mut g = self.lock();
        if g.drained {
            return Err(EventsError::unavailable("memory bus drained"));
        }
        let log_len = g.log.len();
        let d = g
            .durables
            .entry(spec.durable.clone())
            .or_insert_with(|| Durable {
                cursor: if spec.replay_from_start { 0 } else { log_len },
                filters: Vec::new(),
                max_deliver: spec.max_deliver,
                ack_wait: spec.ack_wait,
                tx: None,
                pending: HashMap::new(),
                terminated: HashSet::new(),
            });
        d.filters.clone_from(&spec.filter_subjects);
        d.max_deliver = spec.max_deliver;
        d.ack_wait = spec.ack_wait;
        d.tx = Some(tx);
        g.deliver_from_cursor(&spec.durable, now);
        drop(g);
        Ok(rx.boxed())
    }
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Inner {
    fn matches(filters: &[String], subject: &str) -> bool {
        filters.is_empty() || filters.iter().any(|f| subject::matches(f, subject))
    }

    /// Offer `log[index]` to every live durable whose cursor has not passed it.
    fn fan_out(&mut self, index: usize, now: SystemTime) {
        let names: Vec<String> = self
            .durables
            .iter()
            .filter(|(_, d)| d.tx.is_some() && d.cursor <= index)
            .map(|(n, _)| n.clone())
            .collect();
        for name in names {
            self.deliver_from_cursor(&name, now);
        }
    }

    /// Deliver every matching message from the durable's cursor to the end of the log; the
    /// cursor advances only past messages that were delivered or filtered out.
    fn deliver_from_cursor(&mut self, name: &str, now: SystemTime) {
        let log_len = self.log.len();
        let Some(start) = self.durables.get(name).map(|d| d.cursor) else {
            return;
        };
        for index in start..log_len {
            let matched = {
                let d = &self.durables[name];
                Self::matches(&d.filters, &self.log[index].subject)
            };
            if matched && !self.deliver(name, index, 1, now) {
                return;
            }
            if let Some(d) = self.durables.get_mut(name) {
                d.cursor = index + 1;
            }
        }
    }

    /// Send one delivery and record it as pending; `false` when the subscriber is gone.
    pub(super) fn deliver(
        &mut self,
        name: &str,
        index: usize,
        attempt: u32,
        now: SystemTime,
    ) -> bool {
        let published = self.log[index].clone();
        let id = published.envelope.id;
        let me = self.me.clone();
        let Some(d) = self.durables.get_mut(name) else {
            return false;
        };
        let Some(tx) = d.tx.as_ref() else {
            return false;
        };
        let delivery = RawDelivery {
            raw: published.envelope,
            attempt,
            stream_sequence: Some(index as u64 + 1),
            consumer_sequence: None,
            pending: Some(d.pending.len() as u64),
            headers: published.headers,
            ack: AckHandle::new(MemAcker {
                inner: me,
                durable: name.to_owned(),
                id,
                attempt,
            }),
        };
        if tx.unbounded_send(delivery).is_err() {
            d.tx = None;
            return false;
        }
        d.pending.insert(
            id,
            Pending {
                log_index: index,
                attempt,
                due: now + d.ack_wait,
            },
        );
        true
    }

    pub(super) fn record(&mut self, durable: &str, id: uuid::Uuid, attempt: u32, kind: AckKind) {
        let now_due = match &kind {
            AckKind::Ack | AckKind::Term(_) => None,
            AckKind::Nak(delay) => Some(delay.unwrap_or_default()),
            AckKind::Progress => self.durables.get(durable).map(|d| d.ack_wait),
        };
        self.acks.push(AckEvent { id, attempt, kind });
        let Some(d) = self.durables.get_mut(durable) else {
            return;
        };
        match now_due {
            None => {
                d.pending.remove(&id);
                d.terminated.insert(id);
            }
            Some(delay) => {
                if let Some(p) = d.pending.get_mut(&id) {
                    p.due = SystemTime::UNIX_EPOCH
                        + (p.due
                            .duration_since(SystemTime::UNIX_EPOCH)
                            .unwrap_or_default()
                            .saturating_sub(d.ack_wait))
                        + delay;
                }
            }
        }
    }
}

struct MemAcker {
    inner: Weak<Mutex<Inner>>,
    durable: String,
    id: uuid::Uuid,
    attempt: u32,
}

impl MemAcker {
    fn record(&self, kind: AckKind) -> Result<()> {
        let Some(inner) = self.inner.upgrade() else {
            return Err(EventsError::unavailable("memory bus dropped"));
        };
        lock(&inner).record(&self.durable, self.id, self.attempt, kind);
        Ok(())
    }
}

impl Acker for MemAcker {
    fn ack(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.record(AckKind::Ack) })
    }
    fn nak(&self, delay: Option<Duration>) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.record(AckKind::Nak(delay)) })
    }
    fn term(&self, reason: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.record(AckKind::Term(reason)) })
    }
    fn progress(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.record(AckKind::Progress) })
    }
}

impl Publisher for Memory {
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>> {
        let span = tracing::info_span!(
            "events.publish",
            messaging.system = "memory",
            messaging.operation.type = "publish",
            messaging.destination.name = %raw.subject,
            messaging.message.id = %raw.id,
            messaging.message.body.size = raw.body.len(),
        );
        Box::pin(async move {
            let _enter = span.enter();
            self.publish_inner(raw, headers)
        })
    }
}

impl Subscriber for Memory {
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        Box::pin(async move { self.subscribe_inner(&spec) })
    }
}

impl fmt::Debug for Memory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let g = self.lock();
        f.debug_struct("Memory")
            .field("published", &g.log.len())
            .field("durables", &g.durables.len())
            .field("acks", &g.acks.len())
            .field("failing", &g.failing)
            .finish_non_exhaustive()
    }
}
