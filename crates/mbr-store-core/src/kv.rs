//! `KvStore` port: the minimal document store `kv_suite` exercises (TTL + prefix listing).

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Cursor, Limit, Page, Result};

/// A stored value with its key and optional expiry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvEntry<V> {
    /// Full key.
    pub key: String,
    /// Stored value.
    pub value: V,
    /// When the entry stops being visible, if a TTL was given.
    pub expires_at: Option<DateTime<Utc>>,
}

/// Key/value port with TTLs and stable prefix paging.
pub trait KvStore: Send + Sync {
    /// Value type.
    type Value: Serialize + DeserializeOwned + Send + Sync;

    /// Fetch a live entry; `Ok(None)` when missing or expired.
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<KvEntry<Self::Value>>>> + Send;

    /// Insert or overwrite; `ttl` sets `expires_at = now + ttl`.
    fn put(
        &self,
        key: &str,
        value: Self::Value,
        ttl: Option<Duration>,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Remove an entry; `true` if a live entry existed.
    fn delete(&self, key: &str) -> impl Future<Output = Result<bool>> + Send;

    /// Live entries whose key starts with `prefix`, in key order, paged by keyset cursor over
    /// the key.
    fn list_prefix(
        &self,
        prefix: &str,
        limit: Limit,
        cursor: Option<Cursor>,
    ) -> impl Future<Output = Result<Page<KvEntry<Self::Value>>>> + Send;
}

#[cfg(feature = "mem")]
pub use mem::MemoryKv;

#[cfg(feature = "mem")]
mod mem {
    #![allow(
        clippy::unused_async_trait_impl,
        clippy::significant_drop_tightening,
        reason = "the memory adapter answers synchronously under one lock"
    )]

    use std::collections::BTreeMap;
    use std::ops::Bound;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, SystemTime};

    use chrono::{DateTime, Utc};
    use mbr_testkit::Clock;
    use serde::Serialize;
    use serde::de::DeserializeOwned;

    use super::{KvEntry, KvStore};
    use crate::{Cursor, Limit, Page, Result};

    struct Stored<V> {
        value: V,
        expires_at: Option<SystemTime>,
    }

    /// In-memory [`KvStore`] whose TTLs are evaluated against an injected [`Clock`].
    pub struct MemoryKv<V, C: Clock> {
        map: Arc<Mutex<BTreeMap<String, Stored<V>>>>,
        clock: C,
    }

    impl<V, C: Clock + Clone> Clone for MemoryKv<V, C> {
        fn clone(&self) -> Self {
            Self {
                map: Arc::clone(&self.map),
                clock: self.clock.clone(),
            }
        }
    }

    impl<V, C: Clock> std::fmt::Debug for MemoryKv<V, C> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let n = self.map.lock().map_or(0, |m| m.len());
            f.debug_struct("MemoryKv")
                .field("entries", &n)
                .finish_non_exhaustive()
        }
    }

    impl<V, C: Clock> MemoryKv<V, C> {
        /// Empty store.
        pub fn new(clock: C) -> Self {
            Self {
                map: Arc::new(Mutex::new(BTreeMap::new())),
                clock,
            }
        }

        fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Stored<V>>> {
            self.map.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn live(now: SystemTime, s: &Stored<V>) -> bool {
            s.expires_at.is_none_or(|exp| exp > now)
        }

        fn entry(key: &str, s: &Stored<V>) -> KvEntry<V>
        where
            V: Clone,
        {
            KvEntry {
                key: key.to_owned(),
                value: s.value.clone(),
                expires_at: s.expires_at.map(DateTime::<Utc>::from),
            }
        }
    }

    impl<V, C> KvStore for MemoryKv<V, C>
    where
        V: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
        C: Clock,
    {
        type Value = V;

        async fn get(&self, key: &str) -> Result<Option<KvEntry<V>>> {
            let now = self.clock.now();
            let map = self.lock();
            Ok(map
                .get(key)
                .filter(|s| Self::live(now, s))
                .map(|s| Self::entry(key, s)))
        }

        async fn put(&self, key: &str, value: V, ttl: Option<Duration>) -> Result<()> {
            let expires_at = ttl.map(|ttl| self.clock.now() + ttl);
            let mut map = self.lock();
            map.insert(key.to_owned(), Stored { value, expires_at });
            Ok(())
        }

        async fn delete(&self, key: &str) -> Result<bool> {
            let now = self.clock.now();
            let mut map = self.lock();
            Ok(map.remove(key).is_some_and(|s| Self::live(now, &s)))
        }

        async fn list_prefix(
            &self,
            prefix: &str,
            limit: Limit,
            cursor: Option<Cursor>,
        ) -> Result<Page<KvEntry<V>>> {
            let after: Option<String> = cursor.map(|c| c.decode()).transpose()?;
            let now = self.clock.now();
            let map = self.lock();
            let start = after.map_or_else(|| Bound::Included(prefix.to_owned()), Bound::Excluded);
            let rows: Vec<KvEntry<V>> = map
                .range::<String, _>((start, Bound::Unbounded))
                .take_while(|(k, _)| k.starts_with(prefix))
                .filter(|(_, s)| Self::live(now, s))
                .map(|(k, s)| Self::entry(k, s))
                .take(limit.fetch_count() as usize)
                .collect();
            Ok(Page::from_rows(rows, limit, |e| e.key.clone()))
        }
    }
}
