//! `JetStream` KV behind a small [`Kv`] trait, with [`Lease`] (singleton coordination) and
//! [`Switches`] (runtime toggles) built on top; [`MemoryKv`] (feature `mem`) runs the same
//! code without a broker.

mod lease;
mod switches;

use std::fmt;
use std::time::Duration;

use async_nats::jetstream::Context;
use async_nats::jetstream::context::{CreateKeyValueErrorKind, KeyValueErrorKind};
use async_nats::jetstream::kv::{
    self, CreateErrorKind, EntryErrorKind, Operation, Store, UpdateErrorKind, WatchErrorKind,
};
use async_nats::jetstream::stream::StorageType;
use bytes::Bytes;
use futures::StreamExt as _;
use futures::stream::BoxStream;
use mbr_events_core::{EventsError, Result};

pub use lease::{Lease, LeaseLost};
#[cfg(feature = "mem")]
pub use mem::MemoryKv;
pub use switches::Switches;

/// One key's current value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The key.
    pub key: String,
    /// The value (empty for a deletion).
    pub value: Bytes,
    /// Revision that wrote this entry; the CAS token for [`Kv::update`] and [`Kv::delete`].
    pub revision: u64,
    /// `true` when the entry is a delete marker (only seen from [`Kv::watch_all`]).
    pub deleted: bool,
}

/// Changes to every key, in order.
pub type Entries = BoxStream<'static, Result<Entry>>;

/// The KV operations [`Lease`] and [`Switches`] need.
///
/// Conflicts are values, not errors: `create` on an existing key and `update`/`delete` with a
/// stale revision return `None`/`false`, so callers never match on error kinds. Errors are
/// transport or configuration failures.
pub trait Kv: Clone + Send + Sync + 'static {
    /// Create `key` only if it does not exist (or was deleted). `None` when it exists.
    fn create(&self, key: &str, value: Bytes) -> impl Future<Output = Result<Option<u64>>> + Send;

    /// The current value, `None` when missing or deleted.
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<Entry>>> + Send;

    /// Unconditional write; returns the new revision.
    fn put(&self, key: &str, value: Bytes) -> impl Future<Output = Result<u64>> + Send;

    /// Compare-and-swap: write only if the current revision is `revision`.
    fn update(
        &self,
        key: &str,
        value: Bytes,
        revision: u64,
    ) -> impl Future<Output = Result<Option<u64>>> + Send;

    /// Delete only if the current revision is `revision`; `false` when it moved on.
    fn delete(&self, key: &str, revision: u64) -> impl Future<Output = Result<bool>> + Send;

    /// Every live entry, once.
    fn entries(&self) -> impl Future<Output = Result<Vec<Entry>>> + Send;

    /// Current values followed by every later change (deletes included).
    fn watch_all(&self) -> impl Future<Output = Result<Entries>> + Send;
}

/// A `JetStream` KV bucket.
#[derive(Clone)]
pub struct JetStreamKv {
    store: Store,
    bucket: String,
}

impl JetStreamKv {
    /// Open an existing bucket.
    ///
    /// # Errors
    /// `Config` when the bucket does not exist or the name is invalid; `Unavailable` otherwise.
    pub async fn open(js: &Context, bucket: &str) -> Result<Self> {
        let store = js.get_key_value(bucket).await.map_err(|e| match e.kind() {
            KeyValueErrorKind::InvalidStoreName => {
                EventsError::config(format!("kv bucket {bucket}: invalid name"))
            }
            KeyValueErrorKind::GetBucket => {
                EventsError::config(format!("kv bucket {bucket} not found"))
            }
            KeyValueErrorKind::JetStream => {
                EventsError::unavailable(format!("kv bucket {bucket}: {e}"))
            }
        })?;
        Ok(Self {
            store,
            bucket: bucket.to_owned(),
        })
    }

    /// Bucket name.
    #[must_use]
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// The underlying store, for operations this crate does not wrap.
    #[must_use]
    pub const fn store(&self) -> &Store {
        &self.store
    }
}

/// Create the bucket (file storage, history 1) or update its `max_age`, then open it.
///
/// Leases call this with `2 * ttl` so an abandoned key is eventually swept by the server.
///
/// # Errors
/// `Config` for an invalid bucket name, `Timeout`/`Unavailable` when the server did not answer.
pub async fn ensure_kv(js: &Context, bucket: &str, max_age: Duration) -> Result<JetStreamKv> {
    let cfg = kv::Config {
        bucket: bucket.to_owned(),
        history: 1,
        max_age,
        storage: StorageType::File,
        ..kv::Config::default()
    };
    let store = js
        .create_or_update_key_value(cfg)
        .await
        .map_err(|e| match e.kind() {
            CreateKeyValueErrorKind::InvalidStoreName
            | CreateKeyValueErrorKind::TooLongHistory
            | CreateKeyValueErrorKind::LimitMarkersNotSupported => {
                EventsError::config(format!("kv bucket {bucket}: {e}"))
            }
            CreateKeyValueErrorKind::TimedOut => EventsError::unavailable(format!(
                "kv bucket {bucket}: timed out creating the bucket"
            )),
            CreateKeyValueErrorKind::JetStream | CreateKeyValueErrorKind::BucketCreate => {
                EventsError::unavailable(format!("kv bucket {bucket}: {e}"))
            }
        })?;
    Ok(JetStreamKv {
        store,
        bucket: bucket.to_owned(),
    })
}

fn invalid_key(key: &str) -> EventsError {
    EventsError::config(format!("kv key {key:?} is not valid"))
}

fn from_store(e: kv::Entry) -> Entry {
    Entry {
        key: e.key,
        value: e.value,
        revision: e.revision,
        deleted: !matches!(e.operation, Operation::Put),
    }
}

impl Kv for JetStreamKv {
    async fn create(&self, key: &str, value: Bytes) -> Result<Option<u64>> {
        match self.store.create(key, value).await {
            Ok(rev) => Ok(Some(rev)),
            Err(e) => match e.kind() {
                CreateErrorKind::AlreadyExists => Ok(None),
                CreateErrorKind::InvalidKey => Err(invalid_key(key)),
                CreateErrorKind::Publish | CreateErrorKind::Ack | CreateErrorKind::Other => {
                    Err(crate::error::transport("kv create", &e))
                }
            },
        }
    }

    async fn get(&self, key: &str) -> Result<Option<Entry>> {
        match self.store.entry(key).await {
            Ok(entry) => Ok(entry.map(from_store).filter(|e| !e.deleted)),
            Err(e) => match e.kind() {
                EntryErrorKind::InvalidKey => Err(invalid_key(key)),
                EntryErrorKind::TimedOut | EntryErrorKind::Other => {
                    Err(crate::error::transport("kv get", &e))
                }
            },
        }
    }

    async fn put(&self, key: &str, value: Bytes) -> Result<u64> {
        self.store
            .put(key, value)
            .await
            .map_err(|e| crate::error::transport("kv put", &e))
    }

    async fn update(&self, key: &str, value: Bytes, revision: u64) -> Result<Option<u64>> {
        match self.store.update(key, value, revision).await {
            Ok(rev) => Ok(Some(rev)),
            Err(e) => match e.kind() {
                UpdateErrorKind::WrongLastRevision => Ok(None),
                UpdateErrorKind::InvalidKey => Err(invalid_key(key)),
                UpdateErrorKind::TimedOut | UpdateErrorKind::Other => {
                    Err(crate::error::transport("kv update", &e))
                }
            },
        }
    }

    async fn delete(&self, key: &str, revision: u64) -> Result<bool> {
        match self.store.delete_expect_revision(key, Some(revision)).await {
            Ok(()) => Ok(true),
            Err(e) => match e.kind() {
                UpdateErrorKind::WrongLastRevision => Ok(false),
                UpdateErrorKind::InvalidKey => Err(invalid_key(key)),
                UpdateErrorKind::TimedOut | UpdateErrorKind::Other => {
                    Err(crate::error::transport("kv delete", &e))
                }
            },
        }
    }

    async fn entries(&self) -> Result<Vec<Entry>> {
        let mut keys = self
            .store
            .keys()
            .await
            .map_err(|e| crate::error::transport("kv keys", &e))?;
        let mut out = Vec::new();
        while let Some(key) = keys.next().await {
            let key = key.map_err(|e| crate::error::transport("kv keys", &e))?;
            if let Some(entry) = self.get(&key).await? {
                out.push(entry);
            }
        }
        Ok(out)
    }

    async fn watch_all(&self) -> Result<Entries> {
        let watch = self.store.watch_all().await.map_err(|e| match e.kind() {
            WatchErrorKind::InvalidKey => EventsError::config(format!("kv watch: {e}")),
            WatchErrorKind::TimedOut | WatchErrorKind::ConsumerCreate | WatchErrorKind::Other => {
                crate::error::transport("kv watch", &e)
            }
        })?;
        Ok(watch
            .map(|item| {
                item.map(from_store)
                    .map_err(|e| crate::error::transport("kv watch", &e))
            })
            .boxed())
    }
}

impl fmt::Debug for JetStreamKv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JetStreamKv")
            .field("bucket", &self.bucket)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "mem")]
mod mem {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use bytes::Bytes;
    use futures::StreamExt as _;
    use mbr_events_core::{EventsError, Result};
    use tokio::sync::mpsc;

    use super::{Entries, Entry, Kv};

    #[derive(Default)]
    struct Inner {
        entries: BTreeMap<String, (Bytes, u64)>,
        revision: u64,
        watchers: Vec<mpsc::UnboundedSender<Result<Entry>>>,
    }

    impl Inner {
        fn write(&mut self, key: &str, value: Bytes, deleted: bool) -> u64 {
            self.revision += 1;
            let revision = self.revision;
            if deleted {
                self.entries.remove(key);
            } else {
                self.entries
                    .insert(key.to_owned(), (value.clone(), revision));
            }
            let entry = Entry {
                key: key.to_owned(),
                value,
                revision,
                deleted,
            };
            self.watchers.retain(|w| w.send(Ok(entry.clone())).is_ok());
            revision
        }

        fn live(&self) -> Vec<Entry> {
            self.entries
                .iter()
                .map(|(key, (value, revision))| Entry {
                    key: key.clone(),
                    value: value.clone(),
                    revision: *revision,
                    deleted: false,
                })
                .collect()
        }
    }

    /// In-memory [`Kv`] with a global revision counter; `Clone` shares the same map.
    ///
    /// No timers: expiry lives in the stored lease value and is judged by the caller's `Clock`.
    #[derive(Clone, Default)]
    pub struct MemoryKv {
        inner: Arc<Mutex<Inner>>,
    }

    impl MemoryKv {
        /// An empty store.
        #[must_use]
        pub fn new() -> Self {
            Self::default()
        }

        fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> Result<T> {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| EventsError::unavailable("memory kv poisoned"))?;
            Ok(f(&mut guard))
        }

        /// Number of live keys.
        ///
        /// # Panics
        /// If the internal lock is poisoned.
        #[must_use]
        pub fn len(&self) -> usize {
            self.with(|i| i.entries.len()).unwrap_or(0)
        }

        /// `true` when no key is live.
        #[must_use]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }

    impl std::fmt::Debug for MemoryKv {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MemoryKv")
                .field("keys", &self.len())
                .finish_non_exhaustive()
        }
    }

    impl Kv for MemoryKv {
        fn create(
            &self,
            key: &str,
            value: Bytes,
        ) -> impl Future<Output = Result<Option<u64>>> + Send {
            std::future::ready(self.with(|i| {
                if i.entries.contains_key(key) {
                    None
                } else {
                    Some(i.write(key, value, false))
                }
            }))
        }

        fn get(&self, key: &str) -> impl Future<Output = Result<Option<Entry>>> + Send {
            std::future::ready(self.with(|i| {
                i.entries.get(key).map(|(value, revision)| Entry {
                    key: key.to_owned(),
                    value: value.clone(),
                    revision: *revision,
                    deleted: false,
                })
            }))
        }

        fn put(&self, key: &str, value: Bytes) -> impl Future<Output = Result<u64>> + Send {
            std::future::ready(self.with(|i| i.write(key, value, false)))
        }

        fn update(
            &self,
            key: &str,
            value: Bytes,
            revision: u64,
        ) -> impl Future<Output = Result<Option<u64>>> + Send {
            std::future::ready(self.with(|i| match i.entries.get(key) {
                Some((_, current)) if *current == revision => Some(i.write(key, value, false)),
                _ => None,
            }))
        }

        fn delete(&self, key: &str, revision: u64) -> impl Future<Output = Result<bool>> + Send {
            std::future::ready(self.with(|i| match i.entries.get(key) {
                Some((_, current)) if *current == revision => {
                    i.write(key, Bytes::new(), true);
                    true
                }
                _ => false,
            }))
        }

        fn entries(&self) -> impl Future<Output = Result<Vec<Entry>>> + Send {
            std::future::ready(self.with(|i| i.live()))
        }

        fn watch_all(&self) -> impl Future<Output = Result<Entries>> + Send {
            let (tx, rx) = mpsc::unbounded_channel();
            let registered = self.with(|i| {
                for entry in i.live() {
                    let _ = tx.send(Ok(entry));
                }
                i.watchers.push(tx);
            });
            std::future::ready(registered.map(|()| {
                futures::stream::unfold(rx, |mut rx| async move {
                    rx.recv().await.map(|item| (item, rx))
                })
                .boxed()
            }))
        }
    }
}
