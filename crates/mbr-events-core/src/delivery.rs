//! What a subscriber yields (`Delivery`), how a handler answers (`Outcome`), and the handler trait.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::future::BoxFuture;
use tokio_util::sync::CancellationToken;

use crate::event::{Envelope, Event, RawEnvelope};
use crate::headers::HeaderMap;
use crate::{EventsError, HandlerError, Result};

/// Adapter-side acknowledgement primitive behind [`AckHandle`].
pub trait Acker: Send + Sync {
    /// Acknowledge: never redeliver.
    fn ack(&self) -> BoxFuture<'_, Result<()>>;
    /// Negative-acknowledge: redeliver after `delay` (adapter default when `None`).
    fn nak(&self, delay: Option<Duration>) -> BoxFuture<'_, Result<()>>;
    /// Terminate: never redeliver, record `reason`.
    fn term(&self, reason: String) -> BoxFuture<'_, Result<()>>;
    /// Extend the ack deadline while work continues.
    fn progress(&self) -> BoxFuture<'_, Result<()>>;
}

/// One-shot acknowledgement for a delivery. `progress` may be called any number of times;
/// `ack`, `nak` and `term` are mutually exclusive and a second call is `EventsError::Other`.
#[derive(Clone)]
pub struct AckHandle {
    inner: Arc<dyn Acker>,
    done: Arc<AtomicBool>,
}

impl AckHandle {
    /// Wrap an adapter acker.
    pub fn new(acker: impl Acker + 'static) -> Self {
        Self {
            inner: Arc::new(acker),
            done: Arc::new(AtomicBool::new(false)),
        }
    }

    /// A handle whose every operation succeeds and records nothing (fixtures).
    #[must_use]
    pub fn noop() -> Self {
        Self::new(NoopAcker)
    }

    fn finish(&self) -> Result<()> {
        if self.done.swap(true, Ordering::AcqRel) {
            return Err(EventsError::other("already acked"));
        }
        Ok(())
    }

    /// `true` once `ack`, `nak` or `term` was called.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    /// Acknowledge.
    ///
    /// # Errors
    /// `Other("already acked")` on a second terminal call; adapter errors otherwise.
    pub async fn ack(&self) -> Result<()> {
        self.finish()?;
        self.inner.ack().await
    }

    /// Request redelivery after `delay`.
    ///
    /// # Errors
    /// As [`AckHandle::ack`].
    pub async fn nak(&self, delay: Option<Duration>) -> Result<()> {
        self.finish()?;
        self.inner.nak(delay).await
    }

    /// Stop redelivery for good.
    ///
    /// # Errors
    /// As [`AckHandle::ack`].
    pub async fn term(&self, reason: &str) -> Result<()> {
        self.finish()?;
        self.inner.term(reason.to_owned()).await
    }

    /// Extend the ack deadline.
    ///
    /// # Errors
    /// Adapter errors.
    pub async fn progress(&self) -> Result<()> {
        self.inner.progress().await
    }
}

impl fmt::Debug for AckHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AckHandle")
            .field("done", &self.is_done())
            .finish_non_exhaustive()
    }
}

struct NoopAcker;

impl Acker for NoopAcker {
    fn ack(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn nak(&self, _delay: Option<Duration>) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn term(&self, _reason: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn progress(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// A delivered message before its payload is typed; what adapters produce.
#[derive(Debug, Clone)]
pub struct RawDelivery {
    /// The envelope (metadata parsed, body intact).
    pub raw: RawEnvelope,
    /// 1-based delivery count.
    pub attempt: u32,
    /// Position in the stream, when the adapter knows it.
    pub stream_sequence: Option<u64>,
    /// Position in the consumer, when the adapter knows it.
    pub consumer_sequence: Option<u64>,
    /// Messages still pending for the consumer after this one.
    pub pending: Option<u64>,
    /// Transport headers as received.
    pub headers: HeaderMap,
    /// Acknowledgement handle.
    pub ack: AckHandle,
}

/// A delivered message with its payload typed as `T` (or the decode error, raw bytes preserved).
#[derive(Debug)]
pub struct Delivery<T> {
    /// The typed envelope, or why it could not be decoded.
    pub envelope: Result<Envelope<T>>,
    /// The envelope as received.
    pub raw: RawEnvelope,
    /// 1-based delivery count.
    pub attempt: u32,
    /// Position in the stream, when the adapter knows it.
    pub stream_sequence: Option<u64>,
    /// Position in the consumer, when the adapter knows it.
    pub consumer_sequence: Option<u64>,
    /// Messages still pending for the consumer after this one.
    pub pending: Option<u64>,
    /// Transport headers as received.
    pub headers: HeaderMap,
    /// Acknowledgement handle.
    pub ack: AckHandle,
}

impl<T: Event> From<RawDelivery> for Delivery<T> {
    fn from(d: RawDelivery) -> Self {
        Self {
            envelope: d.raw.decode(),
            raw: d.raw,
            attempt: d.attempt,
            stream_sequence: d.stream_sequence,
            consumer_sequence: d.consumer_sequence,
            pending: d.pending,
            headers: d.headers,
            ack: d.ack,
        }
    }
}

impl<T> Delivery<T> {
    /// Drop the typed view.
    #[must_use]
    pub fn into_raw(self) -> RawDelivery {
        RawDelivery {
            raw: self.raw,
            attempt: self.attempt,
            stream_sequence: self.stream_sequence,
            consumer_sequence: self.consumer_sequence,
            pending: self.pending,
            headers: self.headers,
            ack: self.ack,
        }
    }
}

/// What a handler decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// Done; acknowledge.
    Ack,
    /// Redeliver after the given delay, or after the configured backoff when `None`.
    Retry(Option<Duration>),
    /// Never redeliver (dead-lettered when enabled).
    Term,
}

/// Per-delivery context handed to a handler alongside the envelope.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct HandlerContext {
    /// 1-based delivery count.
    pub attempt: u32,
    /// Stream position, when known.
    pub stream_sequence: Option<u64>,
    /// Transport headers as received.
    pub headers: HeaderMap,
    /// Cancelled when the consumer loop is shutting down.
    pub cancel: CancellationToken,
}

impl HandlerContext {
    /// Build a context (adapters and test fixtures).
    #[must_use]
    pub const fn new(
        attempt: u32,
        stream_sequence: Option<u64>,
        headers: HeaderMap,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            attempt,
            stream_sequence,
            headers,
            cancel,
        }
    }
}

/// Business logic for one event type. Implemented by any
/// `Fn(Envelope<T>, HandlerContext) -> impl Future<Output = Result<Outcome, HandlerError>>`.
pub trait Handler<T: Event>: Send + Sync + 'static {
    /// Process one delivery.
    fn handle(
        &self,
        envelope: Envelope<T>,
        ctx: HandlerContext,
    ) -> impl Future<Output = std::result::Result<Outcome, HandlerError>> + Send;
}

impl<T, F, Fut> Handler<T> for F
where
    T: Event,
    F: Fn(Envelope<T>, HandlerContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = std::result::Result<Outcome, HandlerError>> + Send,
{
    fn handle(
        &self,
        envelope: Envelope<T>,
        ctx: HandlerContext,
    ) -> impl Future<Output = std::result::Result<Outcome, HandlerError>> + Send {
        self(envelope, ctx)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Recording(Mutex<Vec<String>>);

    impl Acker for Arc<Recording> {
        fn ack(&self) -> BoxFuture<'_, Result<()>> {
            self.0.lock().unwrap().push("ack".into());
            Box::pin(async { Ok(()) })
        }
        fn nak(&self, delay: Option<Duration>) -> BoxFuture<'_, Result<()>> {
            self.0.lock().unwrap().push(format!("nak {delay:?}"));
            Box::pin(async { Ok(()) })
        }
        fn term(&self, reason: String) -> BoxFuture<'_, Result<()>> {
            self.0.lock().unwrap().push(format!("term {reason}"));
            Box::pin(async { Ok(()) })
        }
        fn progress(&self) -> BoxFuture<'_, Result<()>> {
            self.0.lock().unwrap().push("progress".into());
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn double_ack_is_rejected_but_progress_is_free() {
        let rec = Arc::new(Recording::default());
        let h = AckHandle::new(Arc::clone(&rec));
        h.progress().await.unwrap();
        h.progress().await.unwrap();
        assert!(!h.is_done());
        h.nak(Some(Duration::from_secs(7))).await.unwrap();
        assert!(h.is_done());
        let err = h.ack().await.unwrap_err();
        assert_eq!(err.to_string(), "already acked");
        assert!(h.term("x").await.is_err());
        assert_eq!(
            *rec.0.lock().unwrap(),
            ["progress", "progress", "nak Some(7s)"]
        );
        let clone = h.clone();
        assert!(clone.ack().await.is_err(), "clones share the guard");
    }

    #[tokio::test]
    async fn closures_are_handlers() {
        use serde::{Deserialize, Serialize};
        #[derive(Serialize, Deserialize)]
        struct Ping;
        impl Event for Ping {
            const SUBJECT: &'static str = "ping";
        }
        fn takes<H: Handler<Ping>>(h: H) -> H {
            h
        }
        let h = takes(|env: Envelope<Ping>, ctx: HandlerContext| async move {
            assert_eq!(env.subject, "ping");
            assert_eq!(ctx.attempt, 3);
            Ok(Outcome::Ack)
        });
        let env = Envelope::new(&mbr_testkit::FakeClock::epoch(), Ping);
        let ctx = HandlerContext::new(3, None, HeaderMap::new(), CancellationToken::new());
        assert_eq!(h.handle(env, ctx).await.unwrap(), Outcome::Ack);
    }
}
