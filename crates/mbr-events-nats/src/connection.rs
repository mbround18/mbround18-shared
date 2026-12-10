//! [`ConnectionManager`]: one hardened `async-nats` client with state tracking and a
//! `HealthCheck`.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arc_swap::ArcSwap;
use async_nats::{Client, ConnectOptions, Event, ServerAddr};
use mbr_events_core::{EventsError, Result};
use mbr_health::{HealthCheck, Status};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::config::NatsConfig;
use crate::error;

/// Reconnect delay: `min(250ms * 2^attempt, 4s)` (R3).
#[must_use]
pub fn reconnect_delay(attempt: usize) -> Duration {
    const BASE_MS: u64 = 250;
    const CAP: Duration = Duration::from_secs(4);
    let shift = u32::try_from(attempt).unwrap_or(u32::MAX).min(16);
    Duration::from_millis(BASE_MS.saturating_mul(1u64 << shift)).min(CAP)
}

/// Bound on the health probe's `flush()` when `probe_round_trip` is set.
const PROBE_FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Observed state of the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    /// Initial connect in progress.
    Connecting,
    /// Connected to a server.
    Connected,
    /// Lost the server; the client is retrying in the background.
    Reconnecting,
    /// Drained or closed; no further reconnects.
    Closed,
}

impl ConnState {
    /// Short lowercase name for logs and health details.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Reconnecting => "reconnecting",
            Self::Closed => "closed",
        }
    }
}

/// Shared handle to one NATS client. Cheap to clone via `Arc`.
pub struct ConnectionManager {
    client: ArcSwap<Client>,
    state: watch::Receiver<ConnState>,
    drain_timeout: Duration,
    probe_round_trip: bool,
    name: String,
}

impl ConnectionManager {
    /// Connect using `cfg`, waiting up to `cfg.connect_timeout` for the first `Connected` event.
    ///
    /// # Errors
    /// `Config` for unusable settings or rejected credentials, `Timeout` when no server
    /// answered within `connect_timeout`, `Unavailable` for other transport failures.
    pub async fn connect(cfg: &NatsConfig) -> Result<Self> {
        cfg.validate()?;
        // Trees that also carry reqwest/aws-lc-rs have two rustls providers; without an
        // explicit choice the first handshake panics. `install_default` fails only when a
        // provider is already installed, which is fine.
        drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
        if cfg.urls.is_empty() {
            return Err(EventsError::config("NATS_URL is not set"));
        }
        let addrs = cfg
            .urls
            .iter()
            .map(|u| {
                u.parse::<ServerAddr>().map_err(|_| {
                    EventsError::config("NATS_URL contains an unparsable server address")
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let name = cfg.name.clone().unwrap_or_else(|| "mbr-events".to_owned());

        let (tx, rx) = watch::channel(ConnState::Connecting);
        let tx = Arc::new(tx);
        let last_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let mut opts = ConnectOptions::new()
            .name(&name)
            .connection_timeout(cfg.connect_timeout)
            .request_timeout(Some(cfg.request_timeout))
            .retry_on_initial_connect()
            .max_reconnects(None)
            .reconnect_delay_callback(reconnect_delay);
        if cfg.danger_plaintext {
            warn!("NATS_DANGER_PLAINTEXT is set: connecting without TLS");
        } else {
            opts = opts.require_tls(true);
        }
        if let Some(ca) = &cfg.tls_ca_file {
            opts = opts.add_root_certificates(ca.clone());
        }
        if let (Some(cert), Some(key)) = (&cfg.tls_client_cert_file, &cfg.tls_client_key_file) {
            opts = opts.add_client_certificate(cert.clone(), key.clone());
        }
        if cfg.tls_first {
            opts = opts.tls_first();
        }
        opts = cfg.credentials.apply(opts).await?;
        {
            let tx = Arc::clone(&tx);
            let last_error = Arc::clone(&last_error);
            opts = opts.event_callback(move |event| {
                let tx = Arc::clone(&tx);
                let last_error = Arc::clone(&last_error);
                async move {
                    on_event(&event, &tx, &last_error);
                }
            });
        }

        let client = opts
            .connect(addrs)
            .await
            .map_err(|e| error::connect(&e, cfg.connect_timeout))?;

        let mut state = rx.clone();
        let wait = async {
            loop {
                if *state.borrow_and_update() == ConnState::Connected {
                    return;
                }
                if state.changed().await.is_err() {
                    return;
                }
            }
        };
        if tokio::time::timeout(cfg.connect_timeout, wait)
            .await
            .is_err()
        {
            let detail = last_error
                .lock()
                .map_or_default(|g| g.clone())
                .unwrap_or_else(|| "no server answered".to_owned());
            return Err(EventsError::unavailable(format!(
                "nats: not connected after {}: {detail}",
                humantime::format_duration(cfg.connect_timeout)
            )));
        }
        info!(client = %name, servers = cfg.urls.len(), "nats connected");

        Ok(Self {
            client: ArcSwap::from_pointee(client),
            state: rx,
            drain_timeout: cfg.drain_timeout,
            probe_round_trip: cfg.probe_round_trip,
            name,
        })
    }

    /// Wrap an already-connected client (tests, custom setups). State is reported as
    /// `Connected` and never changes.
    #[must_use]
    pub fn from_client(client: Client, drain_timeout: Duration) -> Self {
        let (_tx, rx) = watch::channel(ConnState::Connected);
        Self {
            client: ArcSwap::from_pointee(client),
            state: rx,
            drain_timeout,
            probe_round_trip: false,
            name: "mbr-events".to_owned(),
        }
    }

    /// The current client handle.
    #[must_use]
    pub fn client(&self) -> Arc<Client> {
        self.client.load_full()
    }

    /// Current state.
    #[must_use]
    pub fn state(&self) -> ConnState {
        *self.state.borrow()
    }

    /// Subscribe to state transitions.
    #[must_use]
    pub fn watch(&self) -> watch::Receiver<ConnState> {
        self.state.clone()
    }

    /// Client name sent to the server.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Bound applied by [`Self::drain`].
    #[must_use]
    pub const fn drain_timeout(&self) -> Duration {
        self.drain_timeout
    }

    /// Flush pending publishes and close, bounded by `drain_timeout`.
    ///
    /// # Errors
    /// `Timeout` when the broker did not acknowledge in time; `Unavailable` on transport
    /// failure.
    pub async fn drain(&self) -> Result<()> {
        let client = self.client();
        match tokio::time::timeout(self.drain_timeout, client.drain()).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(error::transport("drain", &e)),
            Err(_) => Err(EventsError::Timeout(self.drain_timeout)),
        }
    }

    async fn probe(&self) -> Status {
        match self.state() {
            ConnState::Connected => {}
            other => return Status::Down(format!("nats: {}", other.as_str()).into()),
        }
        if !self.probe_round_trip {
            return Status::Up;
        }
        let client = self.client();
        match tokio::time::timeout(PROBE_FLUSH_TIMEOUT, client.flush()).await {
            Ok(Ok(())) => Status::Up,
            Ok(Err(_)) => Status::Down("nats: flush failed".into()),
            Err(_) => Status::Degraded("nats: flush timeout".into()),
        }
    }
}

fn on_event(event: &Event, tx: &watch::Sender<ConnState>, last_error: &Mutex<Option<String>>) {
    let next = match event {
        Event::Connected => {
            info!("nats connection established");
            Some(ConnState::Connected)
        }
        Event::Disconnected => {
            warn!("nats disconnected; reconnecting");
            Some(ConnState::Reconnecting)
        }
        Event::Closed => {
            info!("nats connection closed");
            Some(ConnState::Closed)
        }
        Event::ClientError(e) => {
            let text = crate::error::redact_urls(&e.to_string());
            warn!(error = %text, "nats client error");
            if let Ok(mut g) = last_error.lock() {
                *g = Some(text);
            }
            Some(ConnState::Reconnecting)
        }
        Event::ServerError(e) => {
            let text = crate::error::redact_urls(&e.to_string());
            warn!(error = %text, "nats server error");
            if let Ok(mut g) = last_error.lock() {
                *g = Some(text);
            }
            None
        }
        Event::LameDuckMode => {
            warn!("nats server entering lame duck mode");
            None
        }
        Event::SlowConsumer(sid) => {
            warn!(sid, "nats slow consumer");
            None
        }
        Event::Draining => None,
    };
    if let Some(next) = next {
        tx.send_if_modified(|cur| {
            if *cur == next {
                false
            } else {
                *cur = next;
                true
            }
        });
    }
}

impl HealthCheck for ConnectionManager {
    fn name(&self) -> &'static str {
        "nats"
    }

    async fn check(&self) -> Status {
        self.probe().await
    }
}

impl fmt::Debug for ConnectionManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionManager")
            .field("name", &self.name)
            .field("state", &self.state())
            .field("drain_timeout", &self.drain_timeout)
            .field("probe_round_trip", &self.probe_round_trip)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_delay_doubles_and_caps() {
        assert_eq!(reconnect_delay(0), Duration::from_millis(250));
        assert_eq!(reconnect_delay(1), Duration::from_millis(500));
        assert_eq!(reconnect_delay(2), Duration::from_secs(1));
        assert_eq!(reconnect_delay(4), Duration::from_secs(4));
        assert_eq!(reconnect_delay(5), Duration::from_secs(4));
        assert_eq!(reconnect_delay(usize::MAX), Duration::from_secs(4));
    }

    #[test]
    fn events_map_to_states() {
        let (tx, rx) = watch::channel(ConnState::Connecting);
        let last = Mutex::new(None);
        on_event(&Event::Connected, &tx, &last);
        assert_eq!(*rx.borrow(), ConnState::Connected);
        on_event(&Event::Disconnected, &tx, &last);
        assert_eq!(*rx.borrow(), ConnState::Reconnecting);
        on_event(&Event::LameDuckMode, &tx, &last);
        assert_eq!(*rx.borrow(), ConnState::Reconnecting);
        on_event(
            &Event::ClientError(async_nats::ClientError::Other("refused".into())),
            &tx,
            &last,
        );
        assert!(
            last.lock()
                .unwrap()
                .as_deref()
                .is_some_and(|m| m.contains("refused"))
        );
        on_event(&Event::Closed, &tx, &last);
        assert_eq!(*rx.borrow(), ConnState::Closed);
    }

    #[tokio::test]
    async fn connect_requires_url() {
        let err = ConnectionManager::connect(&NatsConfig::default())
            .await
            .unwrap_err();
        assert!(matches!(err, EventsError::Config(m) if m.contains("NATS_URL")));
    }
}
