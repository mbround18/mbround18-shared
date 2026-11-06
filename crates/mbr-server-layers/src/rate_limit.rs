//! [`RateLimitLayer`]: per-key token buckets in a bounded LRU, 429 with `Retry-After`.

use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request};
use axum::response::{IntoResponse as _, Response};
use http::HeaderName;
use http::header::RETRY_AFTER;
use http::request::Parts;
use lru::LruCache;
use mbr_errors::ApiError;
use mbr_testkit::{Clock, SystemClock};
use tower::{Layer, Service};

use crate::util::{BoxFuture, take_ready};

/// Problem code of the 429.
pub const RATE_LIMITED: &str = "rate_limited";

/// Default number of keys tracked before the least recently seen is evicted.
pub const DEFAULT_MAX_KEYS: usize = 10_000;

/// Sustained rate and burst per key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateLimitConfig {
    /// Tokens refilled per second (must be > 0 and finite).
    pub rps: f64,
    /// Bucket capacity: requests allowed at once from an idle key (≥ 1).
    pub burst: u32,
    /// Keys tracked before LRU eviction (≥ 1).
    pub max_keys: usize,
}

impl RateLimitConfig {
    /// `rps` and `burst` with [`DEFAULT_MAX_KEYS`].
    #[must_use]
    pub const fn new(rps: f64, burst: u32) -> Self {
        Self {
            rps,
            burst,
            max_keys: DEFAULT_MAX_KEYS,
        }
    }

    /// Whether the values are usable: positive finite `rps`, `burst ≥ 1`, `max_keys ≥ 1`.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.rps.is_finite() && self.rps > 0.0 && self.burst >= 1 && self.max_keys >= 1
    }
}

/// What a bucket is keyed by.
pub type Key = Arc<str>;

/// Chooses the bucket for a request; `None` lets the request through unlimited.
pub trait KeyExtractor: Send + Sync + 'static {
    /// The key for `parts`.
    fn key(&self, parts: &Parts) -> Option<Key>;
}

/// Key by the peer IP from `ConnectInfo<SocketAddr>` (as inserted by `mbr-server`).
#[derive(Clone, Copy, Debug, Default)]
pub struct IpKey;

impl KeyExtractor for IpKey {
    fn key(&self, parts: &Parts) -> Option<Key> {
        parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| Key::from(addr.ip().to_string()))
    }
}

/// Key by a request header (an API key, a tenant id). Missing header → unlimited.
#[derive(Clone, Debug)]
pub struct HeaderKey(pub HeaderName);

impl KeyExtractor for HeaderKey {
    fn key(&self, parts: &Parts) -> Option<Key> {
        parts
            .headers
            .get(&self.0)
            .and_then(|v| v.to_str().ok())
            .map(Key::from)
    }
}

/// A token bucket: `capacity` tokens, refilled continuously at `refill_per_sec`.
#[derive(Clone, Debug)]
pub(crate) struct TokenBucket {
    capacity: u32,
    refill_per_sec: f64,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub(crate) fn full(capacity: u32, refill_per_sec: f64, now: Instant) -> Self {
        Self {
            capacity,
            refill_per_sec,
            tokens: f64::from(capacity),
            last: now,
        }
    }

    /// Take one token, or say how long until one is available.
    pub(crate) fn try_take(&mut self, now: Instant) -> Result<(), Duration> {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = elapsed
            .mul_add(self.refill_per_sec, self.tokens)
            .min(f64::from(self.capacity));
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            let wait = (1.0 - self.tokens) / self.refill_per_sec;
            Err(Duration::from_secs_f64(wait.max(0.0)))
        }
    }
}

type Buckets = Arc<Mutex<LruCache<Key, TokenBucket>>>;

impl<K: KeyExtractor, C: Clock> Clone for RateLimitLayer<K, C> {
    fn clone(&self) -> Self {
        Self {
            cfg: self.cfg,
            keys: Arc::clone(&self.keys),
            clock: Arc::clone(&self.clock),
            buckets: Arc::clone(&self.buckets),
        }
    }
}

/// Rate limit per [`KeyExtractor`] key with an injectable [`Clock`].
#[derive(Debug)]
pub struct RateLimitLayer<K: KeyExtractor = IpKey, C: Clock = SystemClock> {
    cfg: RateLimitConfig,
    keys: Arc<K>,
    clock: Arc<C>,
    buckets: Buckets,
}

impl RateLimitLayer {
    /// Key by peer IP on the system clock.
    ///
    /// # Panics
    /// If `cfg` is not [`RateLimitConfig::is_valid`].
    #[must_use]
    pub fn new(cfg: RateLimitConfig) -> Self {
        assert!(cfg.is_valid(), "invalid RateLimitConfig {cfg:?}");
        Self {
            cfg,
            keys: Arc::new(IpKey),
            clock: Arc::new(SystemClock),
            buckets: Arc::new(Mutex::new(LruCache::new(
                NonZeroUsize::new(cfg.max_keys).unwrap_or(NonZeroUsize::MIN),
            ))),
        }
    }
}

impl<K: KeyExtractor, C: Clock> RateLimitLayer<K, C> {
    /// Use a different key extractor.
    #[must_use]
    pub fn with_key<K2: KeyExtractor>(self, keys: K2) -> RateLimitLayer<K2, C> {
        RateLimitLayer {
            cfg: self.cfg,
            keys: Arc::new(keys),
            clock: self.clock,
            buckets: self.buckets,
        }
    }

    /// Use a different clock (a `FakeClock` in tests).
    #[must_use]
    pub fn with_clock<C2: Clock>(self, clock: Arc<C2>) -> RateLimitLayer<K, C2> {
        RateLimitLayer {
            cfg: self.cfg,
            keys: self.keys,
            clock,
            buckets: self.buckets,
        }
    }

    /// Number of keys currently tracked.
    #[must_use]
    pub fn tracked_keys(&self) -> usize {
        self.buckets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    fn check(&self, parts: &Parts) -> Result<(), Duration> {
        let Some(key) = self.keys.key(parts) else {
            tracing::debug!(target: "mbr_server_layers::rate_limit", path = parts.uri.path(), "no rate-limit key; request not limited");
            return Ok(());
        };
        let now = self.clock.instant();
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bucket) = buckets.get_mut(&key) {
            return bucket.try_take(now);
        }
        let mut bucket = TokenBucket::full(self.cfg.burst, self.cfg.rps, now);
        let result = bucket.try_take(now);
        buckets.put(key, bucket);
        result
    }
}

impl<S, K: KeyExtractor, C: Clock + 'static> Layer<S> for RateLimitLayer<K, C> {
    type Service = RateLimit<S, K, C>;

    fn layer(&self, inner: S) -> Self::Service {
        RateLimit {
            inner,
            layer: self.clone(),
        }
    }
}

/// Service produced by [`RateLimitLayer`].
#[derive(Debug)]
pub struct RateLimit<S, K: KeyExtractor = IpKey, C: Clock = SystemClock> {
    inner: S,
    layer: RateLimitLayer<K, C>,
}

impl<S: Clone, K: KeyExtractor, C: Clock> Clone for RateLimit<S, K, C> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            layer: self.layer.clone(),
        }
    }
}

fn too_many(retry_after: Duration) -> Response {
    let secs = retry_after.as_secs_f64().ceil().max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let secs = secs as u64;
    let mut response =
        ApiError::too_many_requests(RATE_LIMITED, "too many requests; slow down").into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, http::HeaderValue::from(secs));
    response
}

impl<S, K, C> Service<Request> for RateLimit<S, K, C>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
    K: KeyExtractor,
    C: Clock + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        let (parts, body) = req.into_parts();
        if let Err(retry_after) = self.layer.check(&parts) {
            return Box::pin(async move { Ok(too_many(retry_after)) });
        }
        let mut inner = take_ready(&mut self.inner);
        Box::pin(async move { inner.call(Request::from_parts(parts, body)).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_bursts_then_refills() {
        let t0 = Instant::now();
        let mut bucket = TokenBucket::full(3, 1.0, t0);
        assert_eq!(bucket.try_take(t0), Ok(()));
        assert_eq!(bucket.try_take(t0), Ok(()));
        assert_eq!(bucket.try_take(t0), Ok(()));
        let wait = bucket.try_take(t0).expect_err("bucket is empty");
        assert_eq!(wait, Duration::from_secs(1));
        assert_eq!(
            bucket
                .try_take(t0 + Duration::from_millis(500))
                .expect_err("half a token"),
            Duration::from_millis(500)
        );
        assert_eq!(bucket.try_take(t0 + Duration::from_secs(1)), Ok(()));
        // Never above capacity.
        let mut idle = TokenBucket::full(2, 10.0, t0);
        idle.tokens = 0.0;
        assert_eq!(idle.try_take(t0 + Duration::from_secs(60)), Ok(()));
        assert_eq!(idle.try_take(t0 + Duration::from_secs(60)), Ok(()));
        assert!(idle.try_take(t0 + Duration::from_secs(60)).is_err());
    }

    #[test]
    fn config_validation() {
        assert!(RateLimitConfig::new(1.0, 1).is_valid());
        assert!(!RateLimitConfig::new(0.0, 1).is_valid());
        assert!(!RateLimitConfig::new(f64::NAN, 1).is_valid());
        assert!(!RateLimitConfig::new(1.0, 0).is_valid());
        assert!(
            !RateLimitConfig {
                max_keys: 0,
                ..RateLimitConfig::new(1.0, 1)
            }
            .is_valid()
        );
    }
}
