//! The `Event` trait and the `Envelope` wire format (`specs/008-events/contracts/envelope.md`).

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use mbr_testkit::Clock;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::headers::{
    APPLICATION_JSON, CONTENT_TYPE, HeaderMap, MBR_CORRELATION_ID, MBR_SCHEMA_VERSION, NATS_MSG_ID,
};
use crate::{EventsError, Result};

/// A typed event: its payload shape, default subject and schema version.
///
/// ```
/// use mbr_events_core::Event;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize, Deserialize)]
/// struct OrderPlaced { order_id: String }
/// impl Event for OrderPlaced { const SUBJECT: &'static str = "orders.placed"; }
/// ```
pub trait Event: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Default publish subject; validated at first use (no wildcards, no empty tokens).
    const SUBJECT: &'static str;
    /// Schema version written to `schema_version` and `Mbr-Schema-Version`.
    const VERSION: u16 = 1;
}

/// Body encoding. JSON is the only shipped codec; the enum exists so another can be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Codec {
    /// `serde_json`, `Content-Type: application/json`.
    #[default]
    Json,
}

/// A typed event plus the metadata every adapter carries in the body.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Envelope<T> {
    /// UUID v7 from the injected clock; the `Nats-Msg-Id`.
    pub id: Uuid,
    /// Subject the event is published to.
    pub subject: String,
    /// When the event happened (informational, never used for ordering).
    #[serde(with = "rfc3339_millis")]
    pub occurred_at: DateTime<Utc>,
    /// Caller-supplied correlation id, omitted from the body when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    /// `Event::VERSION` at publish time.
    pub schema_version: u16,
    /// The event.
    pub payload: T,
}

impl<T: Event> Envelope<T> {
    /// A new envelope on `T::SUBJECT` stamped from `clock`.
    pub fn new(clock: &(impl Clock + ?Sized), payload: T) -> Self {
        let now = clock.now();
        Self {
            id: uuid_v7_at(now),
            subject: T::SUBJECT.to_owned(),
            occurred_at: millis(now),
            correlation_id: None,
            schema_version: T::VERSION,
            payload,
        }
    }

    /// Set the correlation id.
    #[must_use]
    pub fn with_correlation_id(mut self, id: impl Into<String>) -> Self {
        self.correlation_id = Some(id.into());
        self
    }

    /// Publish on a subject other than `T::SUBJECT` (for example tenant-scoped); it must still
    /// match the stream the consumer reads.
    #[must_use]
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    /// Encode the body with [`Codec::Json`].
    ///
    /// # Errors
    /// [`EventsError::Serialize`].
    pub fn encode(&self) -> Result<Bytes> {
        serde_json::to_vec(self)
            .map(Bytes::from)
            .map_err(EventsError::Serialize)
    }

    /// Decode a body produced by [`Envelope::encode`] (any adapter).
    ///
    /// # Errors
    /// [`EventsError::Deserialize`].
    pub fn decode(body: &[u8]) -> Result<Self> {
        serde_json::from_slice(body).map_err(EventsError::Deserialize)
    }

    /// The untyped form: metadata plus encoded body.
    ///
    /// # Errors
    /// [`EventsError::Serialize`].
    pub fn to_raw(&self) -> Result<RawEnvelope> {
        Ok(RawEnvelope {
            id: self.id,
            subject: self.subject.clone(),
            schema_version: self.schema_version,
            correlation_id: self.correlation_id.clone(),
            body: self.encode()?,
        })
    }
}

impl<T> fmt::Debug for Envelope<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Envelope")
            .field("id", &self.id)
            .field("subject", &self.subject)
            .field("occurred_at", &self.occurred_at)
            .field("correlation_id", &self.correlation_id)
            .field("schema_version", &self.schema_version)
            .finish_non_exhaustive()
    }
}

/// An envelope whose payload has not been (or cannot be) typed: what crosses the `dyn` boundary
/// and what the outbox stores.
#[derive(Clone, PartialEq, Eq)]
pub struct RawEnvelope {
    /// Envelope id.
    pub id: Uuid,
    /// Publish subject.
    pub subject: String,
    /// Schema version from the body.
    pub schema_version: u16,
    /// Correlation id from the body.
    pub correlation_id: Option<String>,
    /// The complete encoded envelope.
    pub body: Bytes,
}

/// The metadata fields of a body, without touching `payload`.
#[derive(Deserialize)]
struct Head {
    id: Uuid,
    subject: String,
    #[serde(default)]
    correlation_id: Option<String>,
    schema_version: u16,
}

impl RawEnvelope {
    /// Parse the metadata out of an encoded body.
    ///
    /// # Errors
    /// [`EventsError::Deserialize`] when the body is not an envelope.
    pub fn from_body(body: Bytes) -> Result<Self> {
        let head: Head = serde_json::from_slice(&body).map_err(EventsError::Deserialize)?;
        Ok(Self {
            id: head.id,
            subject: head.subject,
            schema_version: head.schema_version,
            correlation_id: head.correlation_id,
            body,
        })
    }

    /// Type the payload.
    ///
    /// # Errors
    /// [`EventsError::Deserialize`].
    pub fn decode<T: Event>(&self) -> Result<Envelope<T>> {
        Envelope::decode(&self.body)
    }

    /// The publish headers derived from this envelope (`Nats-Msg-Id`, `Content-Type`,
    /// `Mbr-Schema-Version`, `Mbr-Correlation-Id`). Trace context is added by the adapter.
    #[must_use]
    pub fn headers(&self) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(NATS_MSG_ID, self.id.to_string());
        h.insert(CONTENT_TYPE, APPLICATION_JSON);
        h.insert(MBR_SCHEMA_VERSION, self.schema_version.to_string());
        if let Some(c) = &self.correlation_id {
            h.insert(MBR_CORRELATION_ID, c.clone());
        }
        h
    }

    /// Validate the subject for publishing.
    ///
    /// # Errors
    /// [`EventsError::Subject`].
    pub fn validate(&self) -> Result<()> {
        crate::subject::validate_subject(&self.subject)
    }
}

impl fmt::Debug for RawEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawEnvelope")
            .field("id", &self.id)
            .field("subject", &self.subject)
            .field("schema_version", &self.schema_version)
            .field("correlation_id", &self.correlation_id)
            .field("body_len", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// A UUID v7 whose timestamp is `at` (random tail bits).
#[must_use]
pub fn uuid_v7_at(at: SystemTime) -> Uuid {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    Uuid::new_v7(uuid::Timestamp::from_unix(
        uuid::NoContext,
        since.as_secs(),
        since.subsec_nanos(),
    ))
}

/// `SystemTime` to a UTC timestamp truncated to milliseconds.
#[must_use]
pub fn millis(at: SystemTime) -> DateTime<Utc> {
    let dt: DateTime<Utc> = at.into();
    let sub_ms = i64::from(dt.timestamp_subsec_nanos() % 1_000_000);
    dt - chrono::Duration::nanoseconds(sub_ms)
}

mod rfc3339_millis {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::{Deserialize, Deserializer, Serialize as _, Serializer};

    pub(super) fn serialize<S: Serializer>(
        dt: &DateTime<Utc>,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        dt.to_rfc3339_opts(SecondsFormat::Millis, true).serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<DateTime<Utc>, D::Error> {
        let s = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&s)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(serde::de::Error::custom)
    }
}

/// Format a timestamp as the headers do (RFC 3339, milliseconds, `Z`).
#[must_use]
pub fn format_rfc3339(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mbr_testkit::FakeClock;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct OrderPlaced {
        order_id: String,
        total_cents: u64,
    }
    impl Event for OrderPlaced {
        const SUBJECT: &'static str = "orders.placed";
    }

    fn clock() -> FakeClock {
        // 2026-11-05T12:34:56.789Z
        FakeClock::new(UNIX_EPOCH + Duration::from_millis(1_793_882_096_789))
    }

    #[test]
    fn body_matches_contract_shape() {
        let env = Envelope::new(
            &clock(),
            OrderPlaced {
                order_id: "o-1".into(),
                total_cents: 1999,
            },
        )
        .with_correlation_id("req-7f3a");
        let v: serde_json::Value = serde_json::from_slice(&env.encode().unwrap()).unwrap();
        assert_eq!(v["subject"], "orders.placed");
        assert_eq!(v["occurred_at"], "2026-11-05T12:34:56.789Z");
        assert_eq!(v["correlation_id"], "req-7f3a");
        assert_eq!(v["schema_version"], 1);
        assert_eq!(
            v["payload"],
            serde_json::json!({"order_id": "o-1", "total_cents": 1999})
        );
        let id = v["id"].as_str().unwrap();
        assert_eq!(id, id.to_lowercase());
        assert_eq!(Uuid::parse_str(id).unwrap().get_version_num(), 7);
        // Sorted: `serde_json/preserve_order` may be unified in by another crate in the tree.
        let mut keys = v.as_object().unwrap().keys().collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "correlation_id",
                "id",
                "occurred_at",
                "payload",
                "schema_version",
                "subject"
            ]
        );
    }

    #[test]
    fn correlation_id_omitted_when_none() {
        let env = Envelope::new(
            &clock(),
            OrderPlaced {
                order_id: "o".into(),
                total_cents: 1,
            },
        );
        let v: serde_json::Value = serde_json::from_slice(&env.encode().unwrap()).unwrap();
        assert!(v.get("correlation_id").is_none());
        let back: Envelope<OrderPlaced> = Envelope::decode(&env.encode().unwrap()).unwrap();
        assert_eq!(back, env);
    }

    #[test]
    fn uuid_v7_is_time_ordered_and_clock_driven() {
        let c = clock();
        let a = Envelope::new(
            &c,
            OrderPlaced {
                order_id: "a".into(),
                total_cents: 0,
            },
        );
        c.advance(Duration::from_millis(1));
        let b = Envelope::new(
            &c,
            OrderPlaced {
                order_id: "b".into(),
                total_cents: 0,
            },
        );
        assert!(a.id < b.id);
        let (secs, nanos) = a.id.get_timestamp().unwrap().to_unix();
        assert_eq!((secs, nanos / 1_000_000), (1_793_882_096, 789));
    }

    #[test]
    fn raw_round_trip_and_headers() {
        let env = Envelope::new(
            &clock(),
            OrderPlaced {
                order_id: "o".into(),
                total_cents: 1,
            },
        )
        .with_subject("tenant-1.orders.placed")
        .with_correlation_id("c1");
        let raw = env.to_raw().unwrap();
        assert_eq!(raw.subject, "tenant-1.orders.placed");
        let again = RawEnvelope::from_body(raw.body.clone()).unwrap();
        assert_eq!(again, raw);
        let typed: Envelope<OrderPlaced> = raw.decode().unwrap();
        assert_eq!(typed, env);
        let h = raw.headers();
        assert_eq!(h.get(NATS_MSG_ID), Some(env.id.to_string().as_str()));
        assert_eq!(h.get(CONTENT_TYPE), Some("application/json"));
        assert_eq!(h.get(MBR_SCHEMA_VERSION), Some("1"));
        assert_eq!(h.get(MBR_CORRELATION_ID), Some("c1"));
        raw.validate().unwrap();
    }

    #[test]
    fn decode_failures_are_deserialize() {
        #[derive(Serialize, Deserialize)]
        struct Other {
            must_have: String,
        }
        impl Event for Other {
            const SUBJECT: &'static str = "other";
        }
        assert!(matches!(
            Envelope::<OrderPlaced>::decode(b"nope"),
            Err(EventsError::Deserialize(_))
        ));
        assert!(matches!(
            RawEnvelope::from_body(Bytes::from_static(b"{}")),
            Err(EventsError::Deserialize(_))
        ));
        // Right envelope, wrong payload type: the raw head still parses.
        let env = Envelope::new(
            &clock(),
            OrderPlaced {
                order_id: "o".into(),
                total_cents: 1,
            },
        );
        let raw = env.to_raw().unwrap();
        assert!(matches!(
            raw.decode::<Other>(),
            Err(EventsError::Deserialize(_))
        ));
    }

    #[test]
    fn debug_redacts_payload_and_body() {
        let env = Envelope::new(
            &clock(),
            OrderPlaced {
                order_id: "secret-order".into(),
                total_cents: 1,
            },
        );
        let dbg = format!("{env:?}");
        assert!(!dbg.contains("secret-order"), "{dbg}");
        assert!(dbg.contains("orders.placed"));
        let raw = format!("{:?}", env.to_raw().unwrap());
        assert!(!raw.contains("secret-order"), "{raw}");
        assert!(raw.contains("body_len"));
    }
}
