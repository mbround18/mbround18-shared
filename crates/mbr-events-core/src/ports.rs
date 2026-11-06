//! The `Publisher` and `Subscriber` ports every adapter implements.

use std::time::Duration;

use futures::StreamExt as _;
use futures::future::BoxFuture;
use futures::stream::BoxStream;

use crate::backoff::Backoff;
use crate::delivery::{Delivery, RawDelivery};
use crate::event::{Envelope, Event, RawEnvelope};
use crate::headers::HeaderMap;
use crate::{EventsError, Result};

/// What the transport reported for a publish.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Receipt {
    /// Envelope id (`Nats-Msg-Id`).
    pub id: uuid::Uuid,
    /// Stream that stored the message, when the transport knows it.
    pub stream: Option<String>,
    /// Stream sequence, when the transport knows it.
    pub sequence: Option<u64>,
    /// `true` when the transport dropped the message as a duplicate id inside its window.
    pub duplicate: bool,
}

impl Receipt {
    /// A receipt with only the id known.
    #[must_use]
    pub const fn new(id: uuid::Uuid) -> Self {
        Self {
            id,
            stream: None,
            sequence: None,
            duplicate: false,
        }
    }
}

/// A message an adapter has accepted for publishing, as inspectors see it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Published {
    /// Subject it went to.
    pub subject: String,
    /// Headers as sent.
    pub headers: HeaderMap,
    /// Encoded envelope.
    pub body: bytes::Bytes,
    /// The envelope metadata.
    pub envelope: RawEnvelope,
}

impl Published {
    /// Build from a raw envelope and its headers.
    #[must_use]
    pub fn new(envelope: RawEnvelope, headers: HeaderMap) -> Self {
        Self {
            subject: envelope.subject.clone(),
            headers,
            body: envelope.body.clone(),
            envelope,
        }
    }

    /// Type the payload.
    ///
    /// # Errors
    /// [`EventsError::Deserialize`].
    pub fn decode<T: Event>(&self) -> Result<Envelope<T>> {
        self.envelope.decode()
    }
}

/// How a subscription is shaped: the durable consumer, its filters and its delivery policy.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SubscribeSpec {
    /// Stream to read from.
    pub stream: String,
    /// Durable consumer name (one per logical consumer group).
    pub durable: String,
    /// Subjects (NATS wildcards allowed); empty means every subject of the stream.
    pub filter_subjects: Vec<String>,
    /// Attempts before the transport stops redelivering.
    pub max_deliver: u32,
    /// How long a delivery may stay unacknowledged.
    pub ack_wait: Duration,
    /// Redelivery delays by attempt.
    pub backoff: Backoff,
    /// Messages fetched per pull.
    pub batch_size: u32,
    /// How long a pull waits for messages.
    pub expires: Duration,
    /// Start from the first stream message instead of new ones (only on consumer creation).
    pub replay_from_start: bool,
}

impl SubscribeSpec {
    /// Defaults: `max_deliver` 5, `ack_wait` 30s, default backoff, batch 32, expires 5s.
    pub fn new(stream: impl Into<String>, durable: impl Into<String>) -> Self {
        Self {
            stream: stream.into(),
            durable: durable.into(),
            filter_subjects: Vec::new(),
            max_deliver: 5,
            ack_wait: Duration::from_secs(30),
            backoff: Backoff::default(),
            batch_size: 32,
            expires: Duration::from_secs(5),
            replay_from_start: false,
        }
    }

    /// Add a filter subject.
    #[must_use]
    pub fn filter(mut self, subject: impl Into<String>) -> Self {
        self.filter_subjects.push(subject.into());
        self
    }

    /// Set `max_deliver`.
    #[must_use]
    pub const fn max_deliver(mut self, n: u32) -> Self {
        self.max_deliver = n;
        self
    }

    /// Set `ack_wait`.
    #[must_use]
    pub const fn ack_wait(mut self, d: Duration) -> Self {
        self.ack_wait = d;
        self
    }

    /// Set the backoff schedule.
    #[must_use]
    pub fn backoff(mut self, b: Backoff) -> Self {
        self.backoff = b;
        self
    }

    /// Set `batch_size`.
    #[must_use]
    pub const fn batch_size(mut self, n: u32) -> Self {
        self.batch_size = n;
        self
    }

    /// Set `expires`.
    #[must_use]
    pub const fn expires(mut self, d: Duration) -> Self {
        self.expires = d;
        self
    }

    /// Replay from the first message on creation.
    #[must_use]
    pub const fn replay_from_start(mut self, yes: bool) -> Self {
        self.replay_from_start = yes;
        self
    }

    /// Check names, filters and numeric bounds.
    ///
    /// # Errors
    /// [`EventsError::Config`] or [`EventsError::Subject`].
    pub fn validate(&self) -> Result<()> {
        if self.stream.is_empty() || self.stream.contains(['.', ' ', '*', '>']) {
            return Err(EventsError::config("invalid stream name"));
        }
        if self.durable.is_empty() || self.durable.contains(['.', ' ', '*', '>']) {
            return Err(EventsError::config("invalid durable name"));
        }
        for f in &self.filter_subjects {
            crate::subject::validate_filter(f)?;
        }
        if self.max_deliver == 0 {
            return Err(EventsError::config("max_deliver must be >= 1"));
        }
        if self.batch_size == 0 {
            return Err(EventsError::config("batch_size must be >= 1"));
        }
        if self.ack_wait.is_zero() {
            return Err(EventsError::config("ack_wait must be > 0"));
        }
        Ok(())
    }
}

/// Stream of untyped deliveries.
pub type RawDeliveries = BoxStream<'static, RawDelivery>;
/// Stream of typed deliveries.
pub type Deliveries<T> = BoxStream<'static, Delivery<T>>;

/// Publish side of a bus. Adapters implement [`Publisher::publish_raw`]; the typed method is
/// provided.
pub trait Publisher: Send + Sync {
    /// Publish an encoded envelope with the given headers (already containing the id,
    /// content type and schema version; adapters add trace context).
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>>;

    /// Encode and publish a typed envelope.
    fn publish<T: Event>(&self, env: &Envelope<T>) -> BoxFuture<'_, Result<Receipt>> {
        let raw = env.to_raw();
        Box::pin(async move {
            let raw = raw?;
            raw.validate()?;
            let headers = raw.headers();
            self.publish_raw(raw, headers).await
        })
    }
}

/// Subscribe side of a bus. Adapters implement [`Subscriber::subscribe_raw`]; the typed method
/// is provided.
pub trait Subscriber: Send + Sync {
    /// Open (or resume) the durable consumer described by `spec`.
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>>;

    /// `subscribe_raw` with payloads decoded as `T`.
    fn subscribe<T: Event>(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<Deliveries<T>>> {
        Box::pin(async move {
            let raw = self.subscribe_raw(spec).await?;
            Ok(raw.map(Delivery::<T>::from).boxed())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_defaults_and_validation() {
        let s = SubscribeSpec::new("ORDERS", "billing");
        assert_eq!(s.max_deliver, 5);
        assert_eq!(s.ack_wait, Duration::from_secs(30));
        assert_eq!(s.batch_size, 32);
        assert_eq!(s.expires, Duration::from_secs(5));
        s.validate().unwrap();
        s.clone().filter("orders.*").validate().unwrap();
        assert!(s.clone().filter("orders..x").validate().is_err());
        assert!(s.clone().max_deliver(0).validate().is_err());
        assert!(s.clone().batch_size(0).validate().is_err());
        assert!(s.ack_wait(Duration::ZERO).validate().is_err());
        assert!(SubscribeSpec::new("A.B", "d").validate().is_err());
        assert!(SubscribeSpec::new("A", "").validate().is_err());
    }
}
