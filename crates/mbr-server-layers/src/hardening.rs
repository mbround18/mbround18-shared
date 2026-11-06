//! [`Hardening`]: the one-call middleware stack.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::error_handling::HandleErrorLayer;
use axum::extract::DefaultBodyLimit;
use http::StatusCode;
use mbr_config::Lookup;
use mbr_metrics_text::Registry;
use mbr_testkit::RandomSource;
use tower::ServiceBuilder;
use tower::timeout::TimeoutLayer;

use crate::HardeningError;
use crate::body_limit::BodyLimitLayer;
use crate::compression::compression_layer;
use crate::cors::CorsConfig;
use crate::headers::SecurityHeaders;
use crate::metrics::RequestMetricsLayer;
use crate::origin::{OriginGateLayer, OriginPolicy, SameOriginForMutations};
use crate::overload;
#[cfg(feature = "rate-limit")]
use crate::rate_limit::{RateLimitConfig, RateLimitLayer};
use crate::request_id::RequestIdLayer;

/// Request body cap in bytes; `0` disables the cap.
pub const BODY_LIMIT_BYTES: &str = "BODY_LIMIT_BYTES";
/// In-flight request cap before load shedding.
pub const CONCURRENCY_LIMIT: &str = "CONCURRENCY_LIMIT";
/// Per-request timeout in whole seconds; `0` disables it.
pub const REQUEST_TIMEOUT_SECS: &str = "REQUEST_TIMEOUT_SECS";
/// Status for a timed-out request: 408, 503 or 504.
pub const REQUEST_TIMEOUT_STATUS: &str = "REQUEST_TIMEOUT_STATUS";
/// `true`/`false`: send `Strict-Transport-Security`.
pub const HSTS: &str = "HSTS";
/// A full `Content-Security-Policy` value overriding the strict default.
pub const CSP: &str = "CSP";
/// Sustained requests per second per client (with [`RATE_LIMIT_BURST`]).
pub const RATE_LIMIT_RPS: &str = "RATE_LIMIT_RPS";
/// Burst per client (with [`RATE_LIMIT_RPS`]).
pub const RATE_LIMIT_BURST: &str = "RATE_LIMIT_BURST";

/// Default body limit: 4 MiB.
pub const DEFAULT_BODY_LIMIT: usize = 4 * 1024 * 1024;
/// Default concurrency limit.
pub const DEFAULT_CONCURRENCY_LIMIT: usize = 1024;
/// Default request timeout.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The hardening stack, applied to a `Router` in a fixed order:
///
/// 1. body limit → 2. load shed, concurrency limit, (rate limit), timeout → 3. request metrics →
/// 4. trace → 5. security headers → 6. compression → 7. request id → 8. (CORS) →
/// 9. origin gate → 10. the router.
#[derive(Clone)]
pub struct Hardening {
    body_limit: Option<usize>,
    concurrency_limit: usize,
    timeout: Option<Duration>,
    timeout_status: StatusCode,
    metrics: Option<RequestMetricsLayer>,
    trace: bool,
    security_headers: Option<SecurityHeaders>,
    compression: bool,
    request_id: Option<RequestIdLayer>,
    cors: Option<CorsConfig>,
    origin_policy: Option<Arc<dyn OriginPolicy>>,
    #[cfg(feature = "rate-limit")]
    rate_limit: Option<RateLimitConfig>,
}

impl std::fmt::Debug for Hardening {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Hardening");
        d.field("body_limit", &self.body_limit)
            .field("concurrency_limit", &self.concurrency_limit)
            .field("timeout", &self.timeout)
            .field("timeout_status", &self.timeout_status)
            .field("metrics", &self.metrics.is_some())
            .field("trace", &self.trace)
            .field("security_headers", &self.security_headers)
            .field("compression", &self.compression)
            .field("request_id", &self.request_id.is_some())
            .field("cors", &self.cors)
            .field("origin_policy", &self.origin_policy.is_some());
        #[cfg(feature = "rate-limit")]
        d.field("rate_limit", &self.rate_limit);
        d.finish()
    }
}

impl Default for Hardening {
    fn default() -> Self {
        Self::new()
    }
}

impl Hardening {
    /// The hardened defaults: 4 MiB bodies, 1024 in flight, 30 s timeout answered with 408,
    /// tracing, security headers with the strict CSP, compression, request ids, and the
    /// same-origin gate. No metrics, CORS or rate limit until asked for.
    #[must_use]
    pub fn new() -> Self {
        Self {
            body_limit: Some(DEFAULT_BODY_LIMIT),
            concurrency_limit: DEFAULT_CONCURRENCY_LIMIT,
            timeout: Some(DEFAULT_REQUEST_TIMEOUT),
            timeout_status: StatusCode::REQUEST_TIMEOUT,
            metrics: None,
            trace: true,
            security_headers: Some(SecurityHeaders::new()),
            compression: true,
            request_id: Some(RequestIdLayer::new()),
            cors: None,
            origin_policy: Some(Arc::new(SameOriginForMutations::default())),
            #[cfg(feature = "rate-limit")]
            rate_limit: None,
        }
    }

    /// Defaults overridden by the environment keys documented on this module.
    ///
    /// # Errors
    /// [`HardeningError::InvalidEnv`] for an unparsable value, plus the CORS and timeout-status
    /// errors.
    pub fn from_lookup(lookup: &impl Lookup) -> Result<Self, HardeningError> {
        let mut h = Self::new();
        if let Some(raw) = present(lookup, BODY_LIMIT_BYTES) {
            let n: usize = parse(BODY_LIMIT_BYTES, &raw)?;
            h.body_limit = (n > 0).then_some(n);
        }
        if let Some(raw) = present(lookup, CONCURRENCY_LIMIT) {
            let n: usize = parse(CONCURRENCY_LIMIT, &raw)?;
            if n == 0 {
                return Err(invalid(CONCURRENCY_LIMIT, &raw, "must be at least 1"));
            }
            h.concurrency_limit = n;
        }
        if let Some(raw) = present(lookup, REQUEST_TIMEOUT_SECS) {
            let n: u64 = parse(REQUEST_TIMEOUT_SECS, &raw)?;
            h.timeout = (n > 0).then(|| Duration::from_secs(n));
        }
        if let Some(raw) = present(lookup, REQUEST_TIMEOUT_STATUS) {
            let n: u16 = parse(REQUEST_TIMEOUT_STATUS, &raw)?;
            let status = StatusCode::from_u16(n)
                .map_err(|_| HardeningError::InvalidTimeoutStatus { status: n })?;
            h.timeout_status = overload::validate_timeout_status(status)?;
        }
        if let Some(raw) = present(lookup, HSTS) {
            let on = match raw.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => return Err(invalid(HSTS, &raw, "expected true or false")),
            };
            h.security_headers = h.security_headers.map(|s| s.hsts(on));
        }
        if let Some(raw) = present(lookup, CSP) {
            let value = http::HeaderValue::from_str(raw.trim()).map_err(|_| {
                HardeningError::InvalidCsp {
                    reason: "not a valid header value".to_owned(),
                }
            })?;
            h.security_headers = h
                .security_headers
                .map(|s| s.set(http::header::CONTENT_SECURITY_POLICY, value));
        }
        h.cors = CorsConfig::from_lookup(lookup)?;
        #[cfg(feature = "rate-limit")]
        {
            let rps = present(lookup, RATE_LIMIT_RPS);
            let burst = present(lookup, RATE_LIMIT_BURST);
            match (rps, burst) {
                (None, None) => {}
                (Some(rps), Some(burst)) => {
                    let rps_v: f64 = parse(RATE_LIMIT_RPS, &rps)?;
                    let burst_v: u32 = parse(RATE_LIMIT_BURST, &burst)?;
                    let cfg = RateLimitConfig::new(rps_v, burst_v);
                    if !cfg.is_valid() {
                        return Err(invalid(
                            RATE_LIMIT_RPS,
                            &rps,
                            "rps must be positive and burst at least 1",
                        ));
                    }
                    h.rate_limit = Some(cfg);
                }
                (Some(_), None) => {
                    return Err(invalid(
                        RATE_LIMIT_BURST,
                        "",
                        "RATE_LIMIT_RPS is set but RATE_LIMIT_BURST is not",
                    ));
                }
                (None, Some(_)) => {
                    return Err(invalid(
                        RATE_LIMIT_RPS,
                        "",
                        "RATE_LIMIT_BURST is set but RATE_LIMIT_RPS is not",
                    ));
                }
            }
        }
        Ok(h)
    }

    /// [`Self::from_lookup`] on the process environment.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn from_env() -> Result<Self, HardeningError> {
        Self::from_lookup(&mbr_config::ProcessEnv)
    }

    /// Body cap in bytes; `None` disables it.
    #[must_use]
    pub const fn body_limit(mut self, limit: Option<usize>) -> Self {
        self.body_limit = limit;
        self
    }

    /// In-flight cap before shedding (clamped to at least 1).
    #[must_use]
    pub const fn concurrency_limit(mut self, limit: usize) -> Self {
        self.concurrency_limit = if limit == 0 { 1 } else { limit };
        self
    }

    /// Per-request timeout; `None` disables it.
    #[must_use]
    pub const fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Status for timed-out requests.
    ///
    /// # Errors
    /// [`HardeningError::InvalidTimeoutStatus`] unless 408, 503 or 504.
    pub fn timeout_status(mut self, status: StatusCode) -> Result<Self, HardeningError> {
        self.timeout_status = overload::validate_timeout_status(status)?;
        Ok(self)
    }

    /// Record `http_requests_total` and `http_request_duration_seconds` into `registry`.
    ///
    /// # Errors
    /// [`HardeningError::Metrics`] if those families are already registered.
    pub fn metrics(mut self, registry: &Arc<Registry>) -> Result<Self, HardeningError> {
        self.metrics = Some(RequestMetricsLayer::new(registry)?);
        Ok(self)
    }

    /// Toggle the `mbr-telemetry` trace layer.
    #[must_use]
    pub const fn trace(mut self, on: bool) -> Self {
        self.trace = on;
        self
    }

    /// Replace the security header set; `None` disables it.
    #[must_use]
    pub fn security_headers(mut self, headers: Option<SecurityHeaders>) -> Self {
        self.security_headers = headers;
        self
    }

    /// Toggle response compression.
    #[must_use]
    pub const fn compression(mut self, on: bool) -> Self {
        self.compression = on;
        self
    }

    /// Source of request ids; `None` disables the layer.
    #[must_use]
    pub fn request_id(mut self, source: Option<Arc<dyn RandomSource>>) -> Self {
        self.request_id = source.map(RequestIdLayer::from_arc);
        self
    }

    /// Enable CORS for the configured origins; `None` disables it.
    #[must_use]
    pub fn cors(mut self, cors: Option<CorsConfig>) -> Self {
        self.cors = cors;
        self
    }

    /// Replace the origin policy; `None` disables the gate.
    #[must_use]
    pub fn origin_policy(mut self, policy: Option<Arc<dyn OriginPolicy>>) -> Self {
        self.origin_policy = policy;
        self
    }

    /// Enable per-client rate limiting; `None` disables it.
    #[cfg(feature = "rate-limit")]
    #[must_use]
    pub const fn rate_limit(mut self, cfg: Option<RateLimitConfig>) -> Self {
        self.rate_limit = cfg;
        self
    }

    /// Wrap `router` in the stack.
    ///
    /// # Panics
    /// If a rate-limit config fails [`RateLimitConfig::is_valid`] (constructors validate, so
    /// only a hand-built struct can reach this).
    pub fn apply(self, router: Router) -> Router {
        // axum applies `Router::layer` lazily, per request, to handlers that have not been turned
        // into routes yet; a stateful layer such as the concurrency limit would then get a fresh
        // semaphore on every call. `with_state` makes every handler a concrete route first.
        let mut router: Router = router.with_state(());

        // 9. origin gate (innermost: it sees the request last before the router).
        if let Some(policy) = self.origin_policy {
            let allowed = self
                .cors
                .as_ref()
                .map(|c| c.origins().to_vec())
                .unwrap_or_default();
            router = router.layer(OriginGateLayer::new(policy).allowed_origins(allowed));
        }
        // 8. CORS
        if let Some(cors) = &self.cors {
            router = router.layer(cors.layer());
        }
        // 7. request id
        if let Some(request_id) = self.request_id {
            router = router.layer(request_id);
        }
        // 6. compression
        if self.compression {
            router = router.layer(compression_layer());
        }
        // 5. security headers
        if let Some(headers) = &self.security_headers {
            router = router.layer(headers.layer());
        }
        // 4. trace
        if self.trace {
            router = router.layer(mbr_telemetry::axum::trace_layer().finish());
        }
        // 3. metrics
        if let Some(metrics) = self.metrics {
            router = router.layer(metrics);
        }
        // 2. the error-mapped group: load shed → concurrency → (rate limit) → timeout.
        #[cfg(feature = "rate-limit")]
        let rate_limit = self.rate_limit.map(RateLimitLayer::new);
        #[cfg(not(feature = "rate-limit"))]
        let rate_limit: Option<tower::layer::util::Identity> = None;
        router = router.layer(
            ServiceBuilder::new()
                .layer(HandleErrorLayer::new(overload::handler(
                    self.timeout_status,
                )))
                .load_shed()
                .concurrency_limit(self.concurrency_limit)
                .option_layer(rate_limit)
                .option_layer(self.timeout.map(TimeoutLayer::new))
                // `Either` needs both arms to share an error type; the router's is `Infallible`.
                .map_err(axum::BoxError::from),
        );
        // 1. body limit (outermost). axum's own 2 MiB default is switched off either way: this
        // layer is the single cap, and `None` really means unlimited.
        router = router.layer(DefaultBodyLimit::disable());
        if let Some(limit) = self.body_limit {
            router = router.layer(BodyLimitLayer::new(limit));
        }
        router
    }
}

fn present(lookup: &impl Lookup, key: &str) -> Option<String> {
    lookup.get(key).filter(|v| !v.trim().is_empty())
}

fn invalid(name: &'static str, value: &str, reason: &str) -> HardeningError {
    HardeningError::InvalidEnv {
        name,
        value: value.to_owned(),
        reason: reason.to_owned(),
    }
}

fn parse<T: std::str::FromStr>(name: &'static str, raw: &str) -> Result<T, HardeningError>
where
    T::Err: std::fmt::Display,
{
    raw.trim()
        .parse::<T>()
        .map_err(|e| invalid(name, raw, &e.to_string()))
}
