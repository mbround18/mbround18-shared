//! [`NatsBus`]: the `JetStream` publisher + subscriber, and [`Bus`], the runtime choice between
//! it and the in-memory bus.

use std::fmt;
use std::sync::Arc;

use async_nats::jetstream::Context;
use futures::future::BoxFuture;
use mbr_events_core::consumer::Unset;
use mbr_events_core::headers::NATS_MSG_ID;
use mbr_events_core::{
    ConsumerLoop, ConsumerLoopBuilder, ConsumerSpec, EventsError, HeaderMap, Publisher,
    RawDeliveries, RawEnvelope, Receipt, Result, SubscribeSpec, Subscriber,
};
use mbr_health::{HealthCheck, Status};
use mbr_testkit::{Clock, SystemClock};
use tracing::Instrument as _;
#[cfg(feature = "mem")]
use tracing::warn;

use crate::config::NatsConfig;
use crate::connection::ConnectionManager;
use crate::headers::{inject_trace, to_nats};
use crate::stream::{StreamInfo, StreamSpec, ensure_stream};
use crate::{consumer, error};

/// `JetStream`-backed bus. Cheap to clone.
#[derive(Clone)]
pub struct NatsBus {
    conn: Arc<ConnectionManager>,
    js: Context,
    request_timeout: std::time::Duration,
    clock: Arc<dyn Clock>,
}

impl NatsBus {
    /// Connect per `cfg` and wrap the `JetStream` context.
    ///
    /// # Errors
    /// See [`ConnectionManager::connect`].
    pub async fn connect(cfg: &NatsConfig) -> Result<Self> {
        Self::connect_with_clock(cfg, Arc::new(SystemClock)).await
    }

    /// [`Self::connect`] with an explicit clock (tests).
    ///
    /// # Errors
    /// See [`ConnectionManager::connect`].
    pub async fn connect_with_clock(cfg: &NatsConfig, clock: Arc<dyn Clock>) -> Result<Self> {
        let conn = Arc::new(ConnectionManager::connect(cfg).await?);
        Ok(Self::from_manager(conn, cfg.request_timeout, clock))
    }

    /// Build from an existing connection.
    #[must_use]
    pub fn from_manager(
        conn: Arc<ConnectionManager>,
        request_timeout: std::time::Duration,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let mut js = async_nats::jetstream::new((*conn.client()).clone());
        js.set_timeout(request_timeout);
        Self {
            conn,
            js,
            request_timeout,
            clock,
        }
    }

    /// The connection (health check, state, drain).
    #[must_use]
    pub const fn connection(&self) -> &Arc<ConnectionManager> {
        &self.conn
    }

    /// The raw `JetStream` context, for operations this crate does not wrap.
    #[must_use]
    pub const fn jetstream(&self) -> &Context {
        &self.js
    }

    /// The clock used for envelopes and leases.
    #[must_use]
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// Create or reconcile a stream (see [`ensure_stream`]).
    ///
    /// # Errors
    /// See [`ensure_stream`].
    pub async fn ensure_stream(&self, spec: &StreamSpec) -> Result<StreamInfo> {
        ensure_stream(&self.js, spec).await
    }

    /// Open an existing KV bucket (see [`crate::kv::JetStreamKv::open`]).
    ///
    /// # Errors
    /// `Config` when the bucket does not exist.
    pub async fn kv(&self, bucket: &str) -> Result<crate::kv::JetStreamKv> {
        crate::kv::JetStreamKv::open(&self.js, bucket).await
    }

    /// Create or reconcile a KV bucket (see [`crate::kv::ensure_kv`]).
    ///
    /// # Errors
    /// See [`crate::kv::ensure_kv`].
    pub async fn ensure_kv(
        &self,
        bucket: &str,
        max_age: std::time::Duration,
    ) -> Result<crate::kv::JetStreamKv> {
        crate::kv::ensure_kv(&self.js, bucket, max_age).await
    }

    /// Flush and close the connection, bounded by the configured drain timeout.
    ///
    /// # Errors
    /// See [`ConnectionManager::drain`].
    pub async fn drain(&self) -> Result<()> {
        self.conn.drain().await
    }

    /// Start a [`ConsumerLoop`] on this bus: the clock, `messaging.system = "nats"` and W3C
    /// trace-context extraction are preset; add `.handler(..)` (and optionally `.readiness(..)`)
    /// then `.finish()`.
    #[must_use]
    pub fn consumer_loop(
        &self,
        spec: ConsumerSpec,
    ) -> ConsumerLoopBuilder<Self, ConsumerSpec, Unset, ()> {
        ConsumerLoop::builder()
            .bus(self.clone())
            .spec(spec)
            .clock(self.clock())
            .system("nats")
            .trace_hook(crate::headers::extract_trace)
    }
}

impl Publisher for NatsBus {
    fn publish_raw(
        &self,
        raw: RawEnvelope,
        mut headers: HeaderMap,
    ) -> BoxFuture<'_, Result<Receipt>> {
        let span = tracing::info_span!(
            "events.publish",
            messaging.system = "nats",
            messaging.operation.type = "publish",
            messaging.destination.name = %raw.subject,
            messaging.message.id = %raw.id,
            messaging.message.body.size = raw.body.len()
        );
        Box::pin(
            async move {
                raw.validate()?;
                if !headers.contains_key(NATS_MSG_ID) {
                    headers.insert(NATS_MSG_ID, raw.id.to_string());
                }
                inject_trace(&mut headers);
                let timeout = self.request_timeout;
                let ack = {
                    let ack_future = self
                        .js
                        .publish_with_headers(
                            raw.subject.clone(),
                            to_nats(&headers),
                            raw.body.clone(),
                        )
                        .await
                        .map_err(|e| error::publish(&e, &raw.subject, timeout))?;
                    tokio::time::timeout(timeout, ack_future)
                        .await
                        .map_err(|_| EventsError::Timeout(timeout))?
                        .map_err(|e| error::publish(&e, &raw.subject, timeout))?
                };
                let mut receipt = Receipt::new(raw.id);
                receipt.stream = Some(ack.stream);
                receipt.sequence = Some(ack.sequence);
                receipt.duplicate = ack.duplicate;
                Ok(receipt)
            }
            .instrument(span),
        )
    }
}

impl Subscriber for NatsBus {
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        let js = self.js.clone();
        Box::pin(consumer::subscribe(js, spec))
    }
}

impl HealthCheck for NatsBus {
    fn name(&self) -> &'static str {
        "nats"
    }

    async fn check(&self) -> Status {
        self.conn.check().await
    }
}

impl fmt::Debug for NatsBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NatsBus")
            .field("connection", &self.conn)
            .finish_non_exhaustive()
    }
}

/// What [`Bus::from_env`] should do given the environment (pure, for tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Connect to the configured broker.
    Nats,
    /// Use the in-memory bus (and warn once).
    Memory,
    /// Fail: no broker and fallback is not allowed.
    Missing,
}

/// Decide between NATS, the in-memory fallback and a configuration error.
#[must_use]
pub const fn choose(has_broker: bool, allow_inline_fallback: bool) -> Choice {
    match (has_broker, allow_inline_fallback) {
        (true, _) => Choice::Nats,
        (false, true) => Choice::Memory,
        (false, false) => Choice::Missing,
    }
}

/// The bus a service runs on, chosen at startup from `NATS_*`.
#[derive(Clone, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "one instance per process; boxing would only add an indirection"
)]
pub enum Bus {
    /// A real `JetStream` broker.
    Nats(NatsBus),
    /// In-memory (local development only; see `NATS_ALLOW_INLINE_FALLBACK`).
    #[cfg(feature = "mem")]
    Memory(mbr_events_core::Memory),
}

impl Bus {
    /// Read [`NatsConfig::from_env`] and connect, or fall back to memory where allowed.
    ///
    /// # Errors
    /// `Config("NATS_URL is not set")` when no broker is configured and inline fallback is off;
    /// otherwise see [`NatsBus::connect`].
    pub async fn from_env(clock: Arc<dyn Clock>) -> Result<Self> {
        let cfg = NatsConfig::from_env()?;
        Self::from_config(&cfg, clock).await
    }

    /// [`Self::from_env`] with an explicit config.
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub async fn from_config(cfg: &NatsConfig, clock: Arc<dyn Clock>) -> Result<Self> {
        match choose(cfg.has_broker(), cfg.allow_inline_fallback) {
            Choice::Nats => Ok(Self::Nats(NatsBus::connect_with_clock(cfg, clock).await?)),
            Choice::Memory => {
                #[cfg(feature = "mem")]
                {
                    warn!(
                        "NATS_URL is not set; using the in-memory bus (events are process-local)"
                    );
                    Ok(Self::Memory(mbr_events_core::Memory::new(clock)))
                }
                #[cfg(not(feature = "mem"))]
                {
                    drop(clock);
                    Err(EventsError::config(
                        "NATS_URL is not set and the `mem` feature is off",
                    ))
                }
            }
            Choice::Missing => Err(EventsError::config("NATS_URL is not set")),
        }
    }

    /// Whether this is the in-memory fallback.
    #[must_use]
    pub const fn is_memory(&self) -> bool {
        !matches!(self, Self::Nats(_))
    }

    /// Erase into a shared object-safe handle.
    #[must_use]
    pub fn into_dyn(self) -> Arc<dyn mbr_events_core::DynBus> {
        match self {
            Self::Nats(b) => mbr_events_core::boxed_bus(b),
            #[cfg(feature = "mem")]
            Self::Memory(m) => mbr_events_core::boxed_bus(m),
        }
    }
}

impl Publisher for Bus {
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>> {
        match self {
            Self::Nats(b) => b.publish_raw(raw, headers),
            #[cfg(feature = "mem")]
            Self::Memory(m) => m.publish_raw(raw, headers),
        }
    }
}

impl Subscriber for Bus {
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        match self {
            Self::Nats(b) => b.subscribe_raw(spec),
            #[cfg(feature = "mem")]
            Self::Memory(m) => m.subscribe_raw(spec),
        }
    }
}

impl HealthCheck for Bus {
    fn name(&self) -> &'static str {
        "nats"
    }

    async fn check(&self) -> Status {
        match self {
            Self::Nats(b) => b.check().await,
            #[cfg(feature = "mem")]
            Self::Memory(_) => Status::Up,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_decision_table() {
        assert_eq!(choose(true, true), Choice::Nats);
        assert_eq!(choose(true, false), Choice::Nats);
        assert_eq!(choose(false, true), Choice::Memory);
        assert_eq!(choose(false, false), Choice::Missing);
    }

    #[tokio::test]
    async fn missing_url_without_fallback_is_config() {
        let cfg = NatsConfig {
            allow_inline_fallback: false,
            ..NatsConfig::default()
        };
        let err = Bus::from_config(&cfg, Arc::new(SystemClock))
            .await
            .unwrap_err();
        assert!(matches!(err, EventsError::Config(m) if m == "NATS_URL is not set"));
    }

    #[cfg(feature = "mem")]
    #[tokio::test]
    async fn missing_url_with_fallback_is_memory() {
        let cfg = NatsConfig {
            allow_inline_fallback: true,
            ..NatsConfig::default()
        };
        let bus = Bus::from_config(&cfg, Arc::new(SystemClock)).await.unwrap();
        assert!(bus.is_memory());
        assert!(matches!(bus.check().await, Status::Up));
    }
}
