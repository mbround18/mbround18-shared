//! [`AckRecorder`]: wraps any bus and records what the consumer loop did with each delivery,
//! so ack sequences can be asserted identically on `Memory` and NATS.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::BoxFuture;
use mbr_events_core::{
    AckHandle, Acker, HeaderMap, Publisher, RawDeliveries, RawDelivery, RawEnvelope, Receipt,
    Result, SubscribeSpec, Subscriber,
};
use uuid::Uuid;

/// One recorded acknowledgement, transport-independent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ack {
    /// `ack()`.
    Ack,
    /// `nak(delay)`.
    Nak(Option<Duration>),
    /// `term(reason)`.
    Term(String),
}

/// A recorded call: envelope id, attempt and what was called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// Envelope id.
    pub id: Uuid,
    /// Delivery attempt the handle belonged to.
    pub attempt: u32,
    /// The call.
    pub ack: Ack,
}

/// A `Publisher + Subscriber` that delegates to `B` and records every ack/nak/term made through
/// the delivery handles it hands out. `progress()` is passed through but not recorded.
#[derive(Debug, Clone)]
pub struct AckRecorder<B> {
    inner: B,
    log: Arc<Mutex<Vec<Recorded>>>,
}

impl<B> AckRecorder<B> {
    /// Wrap `inner`.
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            log: Arc::default(),
        }
    }

    /// The wrapped bus.
    pub const fn inner(&self) -> &B {
        &self.inner
    }

    /// Every recorded call, in order.
    #[must_use]
    pub fn recorded(&self) -> Vec<Recorded> {
        self.log.lock().unwrap().clone()
    }

    /// The calls made for envelope `id`, in order.
    #[must_use]
    pub fn acks_for(&self, id: Uuid) -> Vec<Ack> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.id == id)
            .map(|r| r.ack.clone())
            .collect()
    }

    /// Number of recorded calls.
    #[must_use]
    pub fn len(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    /// `true` when nothing was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forget every recorded call.
    pub fn clear(&self) {
        self.log.lock().unwrap().clear();
    }

    /// Wait until at least `n` calls were recorded for `id`, or panic after `timeout`.
    pub async fn wait_for(&self, case: &str, id: Uuid, n: usize, timeout: Duration) -> Vec<Ack>
    where
        B: Sync,
    {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let acks = self.acks_for(id);
            if acks.len() >= n {
                return acks;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{case}: expected {n} acks for {id} within {timeout:?}, got {acks:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

struct Recording {
    inner: AckHandle,
    log: Arc<Mutex<Vec<Recorded>>>,
    id: Uuid,
    attempt: u32,
}

impl Recording {
    fn record(&self, ack: Ack) {
        self.log.lock().unwrap().push(Recorded {
            id: self.id,
            attempt: self.attempt,
            ack,
        });
    }
}

impl Acker for Recording {
    fn ack(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let r = self.inner.ack().await;
            self.record(Ack::Ack);
            r
        })
    }

    fn nak(&self, delay: Option<Duration>) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let r = self.inner.nak(delay).await;
            self.record(Ack::Nak(delay));
            r
        })
    }

    fn term(&self, reason: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let r = self.inner.term(&reason).await;
            self.record(Ack::Term(reason));
            r
        })
    }

    fn progress(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.inner.progress())
    }
}

impl<B: Publisher> Publisher for AckRecorder<B> {
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>> {
        self.inner.publish_raw(raw, headers)
    }
}

impl<B: Subscriber> Subscriber for AckRecorder<B> {
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        Box::pin(async move {
            let log = Arc::clone(&self.log);
            let stream = self.inner.subscribe_raw(spec).await?;
            Ok(stream
                .map(move |d: RawDelivery| {
                    let ack = AckHandle::new(Recording {
                        inner: d.ack.clone(),
                        log: Arc::clone(&log),
                        id: d.raw.id,
                        attempt: d.attempt,
                    });
                    RawDelivery { ack, ..d }
                })
                .boxed())
        })
    }
}
