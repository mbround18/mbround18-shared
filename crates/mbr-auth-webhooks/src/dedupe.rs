//! Delivery-id deduplication.

use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use lru::LruCache;

use crate::WebhookError;

/// Delivery ids longer than this are clipped (on a character boundary) before they are stored.
pub const MAX_DELIVERY_ID_LEN: usize = 200;

/// Remembers delivery ids so a redelivery is acknowledged without being processed twice.
pub trait DeliveryDedupe: Send + Sync {
    /// Record `id` at `now`; `true` when it was already recorded and has not expired.
    fn seen(
        &self,
        id: &str,
        now: SystemTime,
    ) -> impl Future<Output = Result<bool, WebhookError>> + Send;
}

/// In-process [`DeliveryDedupe`]: a bounded LRU of ids with a time-to-live.
///
/// Defaults to [`MemoryDedupe::DEFAULT_CAPACITY`] ids and [`MemoryDedupe::DEFAULT_TTL`]. Expired
/// ids are dropped lazily on the next call. Ids are clipped to [`MAX_DELIVERY_ID_LEN`].
#[derive(Debug)]
pub struct MemoryDedupe {
    ttl: Duration,
    seen: Mutex<LruCache<String, SystemTime>>,
}

impl Default for MemoryDedupe {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryDedupe {
    /// Ids remembered at once.
    pub const DEFAULT_CAPACITY: NonZeroUsize = NonZeroUsize::new(10_000).unwrap();
    /// How long an id stays a duplicate.
    pub const DEFAULT_TTL: Duration = Duration::from_hours(24);

    /// The defaults: 10 000 ids, 24 hours.
    #[must_use]
    pub fn new() -> Self {
        Self::with(Self::DEFAULT_CAPACITY, Self::DEFAULT_TTL)
    }

    /// Explicit bounds.
    #[must_use]
    pub fn with(capacity: NonZeroUsize, ttl: Duration) -> Self {
        Self {
            ttl,
            seen: Mutex::new(LruCache::new(capacity)),
        }
    }

    /// Ids currently remembered, expired ones included until the next call evicts them.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// No ids remembered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn record(&self, id: &str, now: SystemTime) -> bool {
        let key: String = id.chars().take(MAX_DELIVERY_ID_LEN).collect();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some((_, at)) = seen.peek_lru()
            && self.expired(*at, now)
        {
            seen.pop_lru();
        }
        let duplicate = seen.get(&key).is_some_and(|at| !self.expired(*at, now));
        if !duplicate {
            seen.put(key, now);
        }
        duplicate
    }

    fn expired(&self, at: SystemTime, now: SystemTime) -> bool {
        now.duration_since(at).is_ok_and(|age| age >= self.ttl)
    }
}

impl DeliveryDedupe for MemoryDedupe {
    fn seen(
        &self,
        id: &str,
        now: SystemTime,
    ) -> impl Future<Output = Result<bool, WebhookError>> + Send {
        std::future::ready(Ok(self.record(id, now)))
    }
}
