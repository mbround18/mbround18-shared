//! `MemoryCache`: a `Clock`-driven in-process cache for tests and single-replica development.
#![allow(
    clippy::unused_async_trait_impl,
    clippy::significant_drop_tightening,
    reason = "the memory adapter answers synchronously under one lock"
)]

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use futures::future::BoxFuture;
use mbr_health::{HealthCheck, Status};
use mbr_testkit::Clock;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Notify;

use crate::core::{get_or_compute_with, validate_ttl};
use crate::{Cache, CacheError, KeyNamespace, LockBackend, LockGuard, Result};

#[derive(Default)]
struct State {
    values: HashMap<String, (String, SystemTime)>,
    locks: HashMap<String, (String, SystemTime)>,
    queues: HashMap<String, VecDeque<String>>,
    notifies: HashMap<String, Arc<Notify>>,
}

struct Shared<C> {
    state: Mutex<State>,
    clock: C,
    tokens: AtomicU64,
}

impl<C> Shared<C> {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// In-memory [`Cache`]. TTLs and lock expiry are evaluated against `clock.now()`, so a
/// `FakeClock` makes expiry deterministic; queue waits use real time (bounded by `timeout`).
/// Cloning shares the same state.
pub struct MemoryCache<C: Clock> {
    ns: KeyNamespace,
    shared: Arc<Shared<C>>,
}

impl<C: Clock> Clone for MemoryCache<C> {
    fn clone(&self) -> Self {
        Self {
            ns: self.ns.clone(),
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<C: Clock> std::fmt::Debug for MemoryCache<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.shared.lock();
        f.debug_struct("MemoryCache")
            .field("service", &self.ns.service())
            .field("values", &s.values.len())
            .field("locks", &s.locks.len())
            .field("queues", &s.queues.len())
            .finish_non_exhaustive()
    }
}

impl<C: Clock + 'static> MemoryCache<C> {
    /// Empty cache for `service` (`[a-z0-9-]{1,32}`).
    ///
    /// # Errors
    /// [`CacheError::InvalidKey`] when `service` is malformed.
    pub fn new(service: &str, clock: C) -> Result<Self> {
        Ok(Self {
            ns: KeyNamespace::new(service)?,
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                clock,
                tokens: AtomicU64::new(1),
            }),
        })
    }

    /// The key namespace.
    #[must_use]
    pub const fn namespace(&self) -> &KeyNamespace {
        &self.ns
    }

    /// Raw stored JSON for a physical key (tests use this to poison a value).
    #[must_use]
    pub fn raw(&self, physical_key: &str) -> Option<String> {
        self.shared
            .lock()
            .values
            .get(physical_key)
            .map(|(v, _)| v.clone())
    }

    /// Overwrite the raw JSON under a physical key, keeping its expiry (or 1 h if absent).
    pub fn set_raw(&self, physical_key: &str, raw: impl Into<String>) {
        let now = self.shared.clock.now();
        let mut s = self.shared.lock();
        let exp = s
            .values
            .get(physical_key)
            .map_or(now + Duration::from_hours(1), |(_, e)| *e);
        s.values.insert(physical_key.to_owned(), (raw.into(), exp));
    }

    /// Whether the physical lock key is currently held (and unexpired).
    #[must_use]
    pub fn lock_held(&self, physical_key: &str) -> bool {
        let now = self.shared.clock.now();
        self.shared
            .lock()
            .locks
            .get(physical_key)
            .is_some_and(|(_, exp)| *exp > now)
    }

    fn now(&self) -> SystemTime {
        self.shared.clock.now()
    }

    fn notify(s: &mut State, queue: &str) -> Arc<Notify> {
        Arc::clone(
            s.notifies
                .entry(queue.to_owned())
                .or_insert_with(|| Arc::new(Notify::new())),
        )
    }
}

impl<C: Clock + 'static> LockBackend for Shared<C> {
    fn release(&self, key: &str, token: &str) -> BoxFuture<'static, Result<bool>> {
        let mut s = self.lock();
        let ours = s.locks.get(key).is_some_and(|(t, _)| t == token);
        if ours {
            s.locks.remove(key);
        }
        Box::pin(async move { Ok(ours) })
    }
}

impl<C: Clock + 'static> Cache for MemoryCache<C> {
    #[tracing::instrument(
        name = "cache.get",
        skip_all,
        fields(db.system = "memory", cache.area = area, cache.hit)
    )]
    async fn get<T: DeserializeOwned + Send>(&self, area: &str, id: &str) -> Result<Option<T>> {
        let key = self.ns.key(area, id)?;
        let now = self.now();
        let mut s = self.shared.lock();
        let Some((raw, exp)) = s.values.get(&key) else {
            tracing::Span::current().record("cache.hit", false);
            return Ok(None);
        };
        if *exp <= now {
            s.values.remove(&key);
            tracing::Span::current().record("cache.hit", false);
            return Ok(None);
        }
        match serde_json::from_str::<T>(raw) {
            Ok(v) => {
                tracing::Span::current().record("cache.hit", true);
                Ok(Some(v))
            }
            Err(e) => {
                s.values.remove(&key);
                Err(CacheError::Serde(e))
            }
        }
    }

    #[tracing::instrument(
        name = "cache.set",
        skip_all,
        fields(db.system = "memory", cache.area = area)
    )]
    async fn set<T: Serialize + Sync>(
        &self,
        area: &str,
        id: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<()> {
        let key = self.ns.key(area, id)?;
        validate_ttl(ttl)?;
        let raw = serde_json::to_string(value)?;
        let exp = self.now() + ttl;
        self.shared.lock().values.insert(key, (raw, exp));
        Ok(())
    }

    #[tracing::instrument(
        name = "cache.delete",
        skip_all,
        fields(db.system = "memory", cache.area = area)
    )]
    async fn delete(&self, area: &str, id: &str) -> Result<bool> {
        let key = self.ns.key(area, id)?;
        let now = self.now();
        let mut s = self.shared.lock();
        Ok(s.values.remove(&key).is_some_and(|(_, exp)| exp > now))
    }

    #[tracing::instrument(
        name = "cache.get_or_compute",
        skip_all,
        fields(db.system = "memory", cache.area = area)
    )]
    async fn get_or_compute<T, F, Fut>(
        &self,
        area: &str,
        id: &str,
        ttl: Duration,
        f: F,
    ) -> Result<T>
    where
        T: Serialize + DeserializeOwned + Send + Sync,
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = Result<T>> + Send,
    {
        get_or_compute_with(self, area, id, ttl, f, tokio::time::sleep).await
    }

    #[tracing::instrument(name = "cache.lock", skip_all, fields(db.system = "memory"))]
    async fn try_lock(&self, id: &str, ttl: Duration) -> Result<Option<LockGuard>> {
        let key = self.ns.lock_key(id)?;
        validate_ttl(ttl)?;
        let now = self.now();
        let token = format!("mem-{}", self.shared.tokens.fetch_add(1, Ordering::Relaxed));
        let mut s = self.shared.lock();
        if s.locks.get(&key).is_some_and(|(_, exp)| *exp > now) {
            return Ok(None);
        }
        s.locks.insert(key.clone(), (token.clone(), now + ttl));
        let backend: Arc<dyn LockBackend> = Arc::clone(&self.shared) as Arc<dyn LockBackend>;
        Ok(Some(LockGuard::new(key, token, backend)))
    }

    #[tracing::instrument(name = "cache.queue_push", skip_all, fields(db.system = "memory"))]
    async fn queue_push<T: Serialize + Sync>(&self, queue: &str, item: &T) -> Result<()> {
        let key = self.ns.queue_key(queue)?;
        let raw = serde_json::to_string(item)?;
        let mut s = self.shared.lock();
        s.queues.entry(key.clone()).or_default().push_back(raw);
        Self::notify(&mut s, &key).notify_one();
        Ok(())
    }

    #[tracing::instrument(name = "cache.queue_pop", skip_all, fields(db.system = "memory"))]
    async fn queue_pop<T: DeserializeOwned + Send>(
        &self,
        queue: &str,
        timeout: Duration,
    ) -> Result<Option<T>> {
        let key = self.ns.queue_key(queue)?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notify = {
                let mut s = self.shared.lock();
                if let Some(raw) = s.queues.get_mut(&key).and_then(VecDeque::pop_front) {
                    return Ok(Some(serde_json::from_str(&raw)?));
                }
                if timeout.is_zero() {
                    return Ok(None);
                }
                Self::notify(&mut s, &key)
            };
            if tokio::time::timeout_at(deadline, notify.notified())
                .await
                .is_err()
            {
                return Ok(None);
            }
        }
    }
}

impl<C: Clock> HealthCheck for MemoryCache<C> {
    fn name(&self) -> &'static str {
        "cache_memory"
    }

    async fn check(&self) -> Status {
        Status::Up
    }
}
