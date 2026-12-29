//! [`ServeOptions`] and (feature `health`) [`HealthRoutes`].

use std::fmt;
use std::time::Duration;

use mbr_config::Lookup;

use crate::ServeError;

/// Environment variable for the drain budget, in whole seconds.
pub const SHUTDOWN_DRAIN_TIMEOUT: &str = "SHUTDOWN_DRAIN_TIMEOUT";

const DEFAULT_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_HTTP2_PING_INTERVAL: Duration = Duration::from_secs(30);
const DEFAULT_HTTP2_PING_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

type Hook = Box<dyn FnOnce() + Send>;

/// Tunables for [`serve_with`](crate::serve_with). `Default` is production-ready.
#[must_use]
pub struct ServeOptions {
    pub(crate) header_read_timeout: Duration,
    pub(crate) drain_timeout: Duration,
    pub(crate) http2_ping_interval: Option<Duration>,
    pub(crate) http2_ping_timeout: Duration,
    pub(crate) idle_timeout: Option<Duration>,
    pub(crate) max_connections: Option<usize>,
    #[cfg(feature = "health")]
    pub(crate) health: Option<HealthRoutes>,
    #[cfg(feature = "telemetry")]
    pub(crate) telemetry: Option<mbr_telemetry::Guard>,
    pub(crate) on_shutdown: Vec<Hook>,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            header_read_timeout: DEFAULT_HEADER_READ_TIMEOUT,
            drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            http2_ping_interval: Some(DEFAULT_HTTP2_PING_INTERVAL),
            http2_ping_timeout: DEFAULT_HTTP2_PING_TIMEOUT,
            idle_timeout: Some(DEFAULT_IDLE_TIMEOUT),
            max_connections: None,
            #[cfg(feature = "health")]
            health: None,
            #[cfg(feature = "telemetry")]
            telemetry: None,
            on_shutdown: Vec::new(),
        }
    }
}

impl fmt::Debug for ServeOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("ServeOptions");
        d.field("header_read_timeout", &self.header_read_timeout)
            .field("drain_timeout", &self.drain_timeout)
            .field("http2_ping_interval", &self.http2_ping_interval)
            .field("http2_ping_timeout", &self.http2_ping_timeout)
            .field("idle_timeout", &self.idle_timeout)
            .field("max_connections", &self.max_connections);
        #[cfg(feature = "health")]
        d.field("health", &self.health.is_some());
        #[cfg(feature = "telemetry")]
        d.field("telemetry", &self.telemetry.is_some());
        d.field("on_shutdown", &self.on_shutdown.len()).finish()
    }
}

impl ServeOptions {
    /// Defaults with `SHUTDOWN_DRAIN_TIMEOUT` applied from `lookup`.
    ///
    /// # Errors
    /// [`ServeError::InvalidOption`] when the variable is set but is not a non-negative integer.
    pub fn from_lookup(lookup: &impl Lookup) -> Result<Self, ServeError> {
        let mut opts = Self::default();
        if let Some(value) = lookup.get(SHUTDOWN_DRAIN_TIMEOUT) {
            let secs: u64 = value.trim().parse().map_err(|e: std::num::ParseIntError| {
                ServeError::InvalidOption {
                    name: SHUTDOWN_DRAIN_TIMEOUT,
                    value: value.clone(),
                    reason: format!("expected whole seconds: {e}"),
                }
            })?;
            opts.drain_timeout = Duration::from_secs(secs);
        }
        Ok(opts)
    }

    /// Defaults with `SHUTDOWN_DRAIN_TIMEOUT` applied from the process environment.
    ///
    /// # Errors
    /// See [`ServeOptions::from_lookup`].
    pub fn from_env() -> Result<Self, ServeError> {
        Self::from_lookup(&mbr_config::ProcessEnv)
    }

    /// How long a connection may take to send a complete request head (default 10 s).
    pub const fn header_read_timeout(mut self, timeout: Duration) -> Self {
        self.header_read_timeout = timeout;
        self
    }

    /// How long in-flight requests get to finish after shutdown starts (default 30 s).
    pub const fn drain_timeout(mut self, timeout: Duration) -> Self {
        self.drain_timeout = timeout;
        self
    }

    /// How long an HTTP/2 connection may be quiet before it is pinged (default 30 s).
    ///
    /// `None` or zero turns pings off, so a peer that vanished is only noticed by TCP.
    pub fn http2_ping_interval(mut self, interval: impl Into<Option<Duration>>) -> Self {
        self.http2_ping_interval = interval.into().filter(|d| !d.is_zero());
        self
    }

    /// How long an HTTP/2 peer has to answer a ping before it is dropped (default 10 s).
    ///
    /// Also how long an idle peer that was told to go away gets to do so.
    pub const fn http2_ping_timeout(mut self, timeout: Duration) -> Self {
        self.http2_ping_timeout = timeout;
        self
    }

    /// How long a connection may go without an open request before it is closed (default 60 s).
    ///
    /// A request is open until its whole response has been handed to the connection, so event
    /// streams and slow downloads are safe; so are `WebSocket`s. On HTTP/1 `header_read_timeout`
    /// applies between requests as well, so the shorter of the two counts. `None` or zero turns
    /// this off.
    pub fn idle_timeout(mut self, timeout: impl Into<Option<Duration>>) -> Self {
        self.idle_timeout = timeout.into().filter(|d| !d.is_zero());
        self
    }

    /// Hold at most `max` connections (at least 1) and let further ones wait (default: no limit).
    ///
    /// Event streams and `WebSocket`s hold a slot for as long as they are connected. Health probes
    /// on the same port wait too, so leave room for them.
    pub fn max_connections(mut self, max: usize) -> Self {
        self.max_connections = Some(max.clamp(1, tokio::sync::Semaphore::MAX_PERMITS));
        self
    }

    /// Mount the health routes and tie the `serving` readiness flag to the accept loop.
    #[cfg(feature = "health")]
    pub fn health(mut self, routes: HealthRoutes) -> Self {
        self.health = Some(routes);
        self
    }

    /// Flush this telemetry guard after the drain, so the shutdown span is exported.
    #[cfg(feature = "telemetry")]
    pub fn telemetry(mut self, guard: mbr_telemetry::Guard) -> Self {
        self.telemetry = Some(guard);
        self
    }

    /// Run `hook` after the drain and before telemetry shuts down. Hooks run in order.
    pub fn on_shutdown(mut self, hook: impl FnOnce() + Send + 'static) -> Self {
        self.on_shutdown.push(Box::new(hook));
        self
    }
}

/// Name of the hard readiness flag `serve` controls.
#[cfg(feature = "health")]
pub const SERVING_FLAG: &str = "serving";

/// The `mbr-health` probe routes plus a `serving` readiness flag that `serve` flips.
///
/// `serving` is `false` until the listener is accepting and becomes `false` again as the first
/// shutdown step, so `/readyz` answers 503 while the service drains.
#[cfg(feature = "health")]
#[derive(Clone, Debug)]
pub struct HealthRoutes {
    router: axum::Router,
    serving: mbr_health::Readiness,
}

#[cfg(feature = "health")]
impl HealthRoutes {
    /// Add the hard check `serving` to `checks` and build the probe router.
    ///
    /// # Panics
    /// If `checks` already registers a check named `serving`.
    #[must_use]
    pub fn new(checks: mbr_health::HealthChecksBuilder) -> Self {
        let serving = mbr_health::Readiness::flags(&[SERVING_FLAG]);
        let checks = checks
            .hard(
                SERVING_FLAG,
                mbr_health::ReadinessCheck::new(SERVING_FLAG, serving.clone()),
            )
            .finish();
        Self {
            router: mbr_health::health_router(checks),
            serving,
        }
    }

    /// The probe router, for callers who merge it themselves.
    pub fn router(&self) -> axum::Router {
        self.router.clone()
    }

    /// The `serving` flag set; read it with `readiness().get("serving")`.
    #[must_use]
    pub fn readiness(&self) -> mbr_health::Readiness {
        self.serving.clone()
    }

    pub(crate) fn into_parts(self) -> (axum::Router, mbr_health::Readiness) {
        (self.router, self.serving)
    }
}

#[cfg(feature = "health")]
impl Default for HealthRoutes {
    fn default() -> Self {
        Self::new(mbr_health::HealthChecks::new())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn defaults() {
        let opts = ServeOptions::default();
        assert_eq!(opts.header_read_timeout, Duration::from_secs(10));
        assert_eq!(opts.drain_timeout, Duration::from_secs(30));
        assert!(opts.on_shutdown.is_empty());
        assert_eq!(opts.http2_ping_interval, Some(Duration::from_secs(30)));
        assert_eq!(opts.http2_ping_timeout, Duration::from_secs(10));
        assert_eq!(opts.idle_timeout, Some(Duration::from_secs(60)));
        assert_eq!(opts.max_connections, None);
    }

    #[test]
    fn drain_timeout_from_lookup() {
        let opts = ServeOptions::from_lookup(&env(&[(SHUTDOWN_DRAIN_TIMEOUT, "5")]))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(opts.drain_timeout, Duration::from_secs(5));
        let opts = ServeOptions::from_lookup(&env(&[])).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(opts.drain_timeout, Duration::from_secs(30));
    }

    #[test]
    fn invalid_drain_timeout_is_an_option_error() {
        let err = ServeOptions::from_lookup(&env(&[(SHUTDOWN_DRAIN_TIMEOUT, "30s")]))
            .err()
            .unwrap_or_else(|| panic!("expected an error"));
        assert_eq!(err.code(), "invalid_option");
        assert!(
            err.to_string().contains("SHUTDOWN_DRAIN_TIMEOUT=\"30s\""),
            "{err}"
        );
        assert_eq!(mbr_config::StartError::from(err).exit_code(), 2);
    }

    #[test]
    fn builders_and_debug() {
        let opts = ServeOptions::default()
            .header_read_timeout(Duration::from_secs(1))
            .drain_timeout(Duration::from_secs(2))
            .on_shutdown(|| {});
        assert_eq!(opts.header_read_timeout, Duration::from_secs(1));
        assert_eq!(opts.drain_timeout, Duration::from_secs(2));
        assert_eq!(opts.on_shutdown.len(), 1);
        assert!(format!("{opts:?}").contains("on_shutdown: 1"));
    }

    #[test]
    fn connection_limits() {
        let opts = ServeOptions::default()
            .http2_ping_interval(Duration::from_secs(1))
            .http2_ping_timeout(Duration::from_secs(2))
            .idle_timeout(Duration::from_secs(3))
            .max_connections(0);
        assert_eq!(opts.http2_ping_interval, Some(Duration::from_secs(1)));
        assert_eq!(opts.http2_ping_timeout, Duration::from_secs(2));
        assert_eq!(opts.idle_timeout, Some(Duration::from_secs(3)));
        assert_eq!(opts.max_connections, Some(1));
        let opts = opts
            .http2_ping_interval(None)
            .idle_timeout(Duration::ZERO)
            .max_connections(usize::MAX);
        assert_eq!(opts.http2_ping_interval, None);
        assert_eq!(opts.idle_timeout, None);
        let _ = tokio::sync::Semaphore::new(opts.max_connections.unwrap_or_default());
    }

    #[cfg(feature = "health")]
    #[test]
    fn serving_starts_false() {
        let routes = HealthRoutes::default();
        assert!(!routes.readiness().get(SERVING_FLAG));
        routes.readiness().set(SERVING_FLAG, true);
        assert!(routes.readiness().get(SERVING_FLAG));
    }
}
