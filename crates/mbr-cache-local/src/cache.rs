//! [`LocalCache`]: the bounded map, its lifetimes and the read-before-forget guard.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mbr_testkit::{Clock, SystemClock};

use crate::metrics::CacheMetrics;
use crate::port::Announce;
use crate::{AnnounceError, CacheKey, ConfigError, Digest, Salt, wire};

/// Ties a builder to its key and value types without owning either.
type Marker<K, V> = PhantomData<(fn(&K), V)>;

struct Entry<V> {
    key: Box<[u8]>,
    value: V,
    stored_at: Instant,
    seq: u64,
}

struct State<V> {
    entries: HashMap<Digest, Entry<V>>,
    /// Entries by age, for eviction.
    order: BTreeMap<(Instant, u64), Digest>,
    seq: u64,
    /// Bumped by every forget and clear.
    generation: u64,
    /// The generation of each key's last forget, and when.
    forgotten: HashMap<Digest, (u64, Instant)>,
    /// Forgets in time order, for pruning `forgotten`.
    forgotten_log: VecDeque<(Instant, Digest, u64)>,
    cleared_at: u64,
}

impl<V> State<V> {
    fn remove(&mut self, digest: &Digest) -> bool {
        self.entries.remove(digest).is_some_and(|e| {
            self.order.remove(&(e.stored_at, e.seq));
            true
        })
    }

    /// Forget-records older than `max_load_time` can go: any ticket that predates them is
    /// refused for its age anyway.
    fn prune(&mut self, now: Instant, max_load_time: Duration) {
        while let Some(&(at, digest, generation)) = self.forgotten_log.front() {
            if now.saturating_duration_since(at) < max_load_time {
                break;
            }
            self.forgotten_log.pop_front();
            if self
                .forgotten
                .get(&digest)
                .is_some_and(|&(g, _)| g == generation)
            {
                self.forgotten.remove(&digest);
            }
        }
    }
}

/// Proof of when a read began. Take it before reading the source of truth, and hand it to
/// [`LocalCache::fill`] with the value read. It can be used once.
#[must_use = "a ticket is used by fill"]
pub struct Ticket {
    digest: Digest,
    key: Box<[u8]>,
    issued: u64,
    issued_at: Instant,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ticket").finish_non_exhaustive()
    }
}

/// What [`LocalCache::fill`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filled {
    /// The value is cached.
    Stored,
    /// The key was forgotten or cleared after the ticket, or the ticket was older than
    /// `max_load_time`: the value is not cached.
    Refused,
}

/// A bounded in-process cache with a lifetime per entry.
///
/// Fill it through [`get_or_load`](Self::get_or_load) (or [`ticket`](Self::ticket) and
/// [`fill`](Self::fill)): a value read before a [`forget`](Self::forget) of its key, from this
/// process or another replica, is refused rather than stored. Entries are kept under a digest
/// of the key, with the key's bytes, so a digest collision is a miss, never another key's
/// value.
pub struct LocalCache<K: ?Sized, V> {
    pub(crate) name: String,
    ttl: Duration,
    max_entries: usize,
    max_load_time: Duration,
    pub(crate) salt: Option<Salt>,
    clock: Arc<dyn Clock>,
    state: Mutex<State<V>>,
    pub(crate) metrics: Arc<CacheMetrics>,
    pub(crate) announcer: OnceLock<Arc<dyn Announce>>,
    #[cfg(feature = "otel")]
    _otel: crate::metrics::otel::Instruments,
    _key: PhantomData<fn(&K)>,
}

impl<K: ?Sized, V> std::fmt::Debug for LocalCache<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalCache")
            .field("name", &self.name)
            .field("ttl", &self.ttl)
            .field("max_entries", &self.max_entries)
            .finish_non_exhaustive()
    }
}

/// Settings for a [`LocalCache`].
#[must_use]
pub struct LocalCacheBuilder<K: ?Sized, V> {
    name: String,
    ttl: Option<Duration>,
    max_entries: Option<usize>,
    max_load_time: Duration,
    salt: Option<Salt>,
    clock: Arc<dyn Clock>,
    _types: Marker<K, V>,
}

impl<K: ?Sized, V> LocalCacheBuilder<K, V> {
    /// How long an entry lives. Required.
    pub const fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// The most entries held. Required.
    pub const fn max_entries(mut self, n: usize) -> Self {
        self.max_entries = Some(n);
        self
    }

    /// The longest a read may take between its ticket and its fill; older tickets are
    /// refused. Default 30 s.
    pub const fn max_load_time(mut self, d: Duration) -> Self {
        self.max_load_time = d;
        self
    }

    /// The salt for key digests, the same on every replica. Required to attach a transport.
    pub fn salt(mut self, salt: Salt) -> Self {
        self.salt = Some(salt);
        self
    }

    /// The clock for lifetimes (its monotonic `instant`). Default the system clock.
    pub fn clock(mut self, clock: impl Clock + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// Validate and build.
    ///
    /// # Errors
    /// The first setting out of range or missing.
    pub fn build(self) -> Result<Arc<LocalCache<K, V>>, ConfigError> {
        let name_ok = (1..=40).contains(&self.name.len())
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !name_ok {
            return Err(ConfigError::Name);
        }
        let ttl = self.ttl.ok_or(ConfigError::Missing("ttl"))?;
        if ttl.is_zero() {
            return Err(ConfigError::Ttl);
        }
        let max_entries = self
            .max_entries
            .ok_or(ConfigError::Missing("max_entries"))?;
        if max_entries == 0 {
            return Err(ConfigError::MaxEntries);
        }
        if self.max_load_time.is_zero() {
            return Err(ConfigError::MaxLoadTime);
        }
        let metrics = Arc::new(CacheMetrics::default());
        Ok(Arc::new(LocalCache {
            #[cfg(feature = "otel")]
            _otel: crate::metrics::otel::register(&self.name, &metrics),
            name: self.name,
            ttl,
            max_entries,
            max_load_time: self.max_load_time,
            salt: self.salt,
            clock: self.clock,
            state: Mutex::new(State {
                entries: HashMap::new(),
                order: BTreeMap::new(),
                seq: 0,
                generation: 0,
                forgotten: HashMap::new(),
                forgotten_log: VecDeque::new(),
                cleared_at: 0,
            }),
            metrics,
            announcer: OnceLock::new(),
            _key: PhantomData,
        }))
    }
}

impl<K: CacheKey + ?Sized, V: Clone> LocalCache<K, V> {
    /// A cache named `name` (`[a-z0-9_]{1,40}`, its namespace on the wire and its metrics
    /// label). Set [`ttl`](LocalCacheBuilder::ttl) and
    /// [`max_entries`](LocalCacheBuilder::max_entries).
    pub fn builder(name: impl Into<String>) -> LocalCacheBuilder<K, V> {
        LocalCacheBuilder {
            name: name.into(),
            ttl: None,
            max_entries: None,
            max_load_time: Duration::from_secs(30),
            salt: None,
            clock: Arc::new(SystemClock),
            _types: PhantomData,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<V>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn digest(&self, key: &K) -> (Digest, Box<[u8]>) {
        let bytes = key.key_bytes();
        (
            Digest::of(self.salt.as_ref(), &bytes),
            Box::from(bytes.as_ref()),
        )
    }

    /// The cached value, if it is live.
    pub fn get(&self, key: &K) -> Option<V> {
        let (digest, bytes) = self.digest(key);
        let now = self.clock.instant();
        let mut state = self.lock();
        let hit = match state.entries.get(&digest) {
            Some(e) if e.key == bytes && now.saturating_duration_since(e.stored_at) < self.ttl => {
                Some(e.value.clone())
            }
            Some(e) if e.key == bytes => {
                state.remove(&digest);
                None
            }
            _ => None,
        };
        drop(state);
        let counter = if hit.is_some() {
            &self.metrics.hits
        } else {
            &self.metrics.misses
        };
        CacheMetrics::bump(counter, 1);
        hit
    }

    /// Take a ticket before reading `key` from the source of truth.
    pub fn ticket(&self, key: &K) -> Ticket {
        let (digest, key) = self.digest(key);
        let issued = self.lock().generation;
        Ticket {
            digest,
            key,
            issued,
            issued_at: self.clock.instant(),
        }
    }

    /// Store the value a ticket's read produced, unless its key was forgotten or the cache
    /// cleared since the ticket was taken, or the ticket is older than `max_load_time`.
    pub fn fill(&self, ticket: Ticket, value: V) -> Filled {
        let now = self.clock.instant();
        let mut state = self.lock();
        state.prune(now, self.max_load_time);
        let refused = now.saturating_duration_since(ticket.issued_at) >= self.max_load_time
            || state.cleared_at > ticket.issued
            || state
                .forgotten
                .get(&ticket.digest)
                .is_some_and(|&(g, _)| g > ticket.issued);
        if refused {
            drop(state);
            CacheMetrics::bump(&self.metrics.refused_fills, 1);
            return Filled::Refused;
        }
        state.remove(&ticket.digest);
        let mut evicted = 0;
        if state.entries.len() >= self.max_entries {
            let expired: Vec<Digest> = state
                .entries
                .iter()
                .filter(|(_, e)| now.saturating_duration_since(e.stored_at) >= self.ttl)
                .map(|(d, _)| *d)
                .collect();
            for d in &expired {
                state.remove(d);
            }
        }
        while state.entries.len() >= self.max_entries {
            let Some((_, oldest)) = state.order.pop_first() else {
                break;
            };
            state.entries.remove(&oldest);
            evicted += 1;
        }
        state.seq += 1;
        let seq = state.seq;
        state.order.insert((now, seq), ticket.digest);
        state.entries.insert(
            ticket.digest,
            Entry {
                key: ticket.key,
                value,
                stored_at: now,
                seq,
            },
        );
        drop(state);
        CacheMetrics::bump(&self.metrics.evictions, evicted);
        Filled::Stored
    }

    /// The cached value, or `load()`'s, stored through a ticket taken before the load.
    ///
    /// # Errors
    /// `load`'s error; nothing is stored.
    #[allow(clippy::future_not_send)] // Send whenever the key, value and loader are.
    pub async fn get_or_load<F, Fut, E>(&self, key: &K, load: F) -> Result<V, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<V, E>>,
    {
        if let Some(v) = self.get(key) {
            return Ok(v);
        }
        let ticket = self.ticket(key);
        let value = load().await?;
        let _ = self.fill(ticket, value.clone());
        Ok(value)
    }

    pub(crate) fn forget_digest(&self, digest: Digest, remote: bool) {
        let now = self.clock.instant();
        let mut state = self.lock();
        state.generation += 1;
        let generation = state.generation;
        state.remove(&digest);
        state.forgotten.insert(digest, (generation, now));
        state.forgotten_log.push_back((now, digest, generation));
        state.prune(now, self.max_load_time);
        drop(state);
        let counter = if remote {
            &self.metrics.forgets_remote
        } else {
            &self.metrics.forgets_local
        };
        CacheMetrics::bump(counter, 1);
    }

    /// Forget `key` here, now, then tell the other replicas.
    ///
    /// The local forget happens when this is called, before the returned future is first
    /// polled, and holds even if the announcement fails.
    ///
    /// # Errors
    /// [`AnnounceError`] when the announcement fails.
    pub fn forget(
        &self,
        key: &K,
    ) -> impl Future<Output = Result<(), AnnounceError>> + Send + 'static {
        self.forget_many(std::iter::once(key))
    }

    /// Forget several keys here, now, then announce them in as few payloads as fit.
    ///
    /// # Errors
    /// [`AnnounceError`] when an announcement fails.
    pub fn forget_many<'k, I>(
        &self,
        keys: I,
    ) -> impl Future<Output = Result<(), AnnounceError>> + Send + 'static
    where
        I: IntoIterator<Item = &'k K>,
        K: 'k,
    {
        let digests: Vec<Digest> = keys
            .into_iter()
            .map(|key| {
                let (digest, _) = self.digest(key);
                self.forget_digest(digest, false);
                digest
            })
            .collect();
        let announcer = self.announcer.get().cloned();
        let namespace = self.name.clone();
        async move {
            let Some(announcer) = announcer else {
                return Ok(());
            };
            let span = tracing::debug_span!(
                "cache.announce",
                cache = %namespace,
                count = digests.len(),
                outcome = tracing::field::Empty,
            );
            for payload in wire::encode(&namespace, &digests) {
                if let Err(e) = announcer.announce_dyn(&namespace, payload).await {
                    span.record("outcome", "error");
                    return Err(e);
                }
            }
            span.record("outcome", "ok");
            Ok(())
        }
    }

    /// Drop every entry, and refuse fills whose tickets came before now.
    pub fn clear(&self) {
        let mut state = self.lock();
        state.generation += 1;
        state.cleared_at = state.generation;
        state.entries.clear();
        state.order.clear();
        drop(state);
        CacheMetrics::bump(&self.metrics.clears, 1);
    }

    /// Live and expired entries held now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Whether nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The cache's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The cache's counters.
    #[must_use]
    pub fn metrics(&self) -> Arc<CacheMetrics> {
        Arc::clone(&self.metrics)
    }
}
