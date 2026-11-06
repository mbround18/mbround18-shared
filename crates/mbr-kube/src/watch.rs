//! Watch-backed readiness: a reflector whose first complete list flips a 003 [`Readiness`]
//! flag, so `/readyz` stays 503 until the pod's caches are populated.

use std::fmt::Debug;
use std::hash::Hash;

use futures::{Stream, StreamExt as _};
use kube::Api;
use kube::Resource;
use kube::runtime::WatchStreamExt;
use kube::runtime::reflector::{self, Store};
use kube::runtime::utils::Backoff;
use kube::runtime::watcher::{self, DefaultBackoff};
use mbr_health::Readiness;
use serde::de::DeserializeOwned;
use tokio::task::JoinHandle;

use crate::{Error, Result};

/// kube's default watcher backoff: exponential from 800 ms to 30 s with jitter, reset after
/// 120 s of health.
#[must_use]
pub fn default_backoff() -> DefaultBackoff {
    DefaultBackoff::default()
}

/// The reflected event stream. Dropping it aborts the readiness task.
pub type WatchStream<K> =
    std::pin::Pin<Box<dyn Stream<Item = watcher::Result<watcher::Event<K>>> + Send>>;

/// A populated-on-poll [`Store`] plus the stream that feeds it.
///
/// The caller owns the stream and must keep polling it (`stream.for_each(|_| async {})` in a
/// task, or merged into a controller). Dropping the stream (or the whole `Watcher`) aborts the
/// task waiting for the first sync.
pub struct Watcher<K: Resource + 'static>
where
    K::DynamicType: Eq + Hash + Clone,
{
    /// Read side of the cache.
    pub store: Store<K>,
    /// Event stream; poll it to keep the store current.
    pub stream: WatchStream<K>,
    flag: &'static str,
}

impl<K: Resource + Clone + Send + Sync + 'static> Watcher<K>
where
    K::DynamicType: Eq + Hash + Clone,
{
    /// Wait for the first complete list (the stream must be polled meanwhile).
    ///
    /// # Errors
    /// [`Error::NotSynced`] when the stream was dropped before syncing.
    pub fn store_ready(&self) -> impl std::future::Future<Output = Result<()>> + Send + 'static {
        let store = self.store.clone();
        let flag = self.flag;
        async move {
            store
                .wait_until_ready()
                .await
                .map_err(|_| Error::NotSynced(flag.to_owned()))
        }
    }
}

impl<K: Resource + Clone + 'static> Debug for Watcher<K>
where
    K::DynamicType: Eq + Hash + Clone,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watcher")
            .field("flag", &self.flag)
            .field("cached", &self.store.len())
            .finish_non_exhaustive()
    }
}

/// [`reflect_into_with`] using [`default_backoff`].
#[must_use = "poll the stream or the store never fills"]
///
/// # Panics
/// If `flag` was not declared in [`Readiness::flags`].
pub fn reflect_into<K>(
    api: Api<K>,
    cfg: watcher::Config,
    readiness: &Readiness,
    flag: &'static str,
) -> Watcher<K>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static,
    K::DynamicType: Eq + Hash + Clone + Default + Send + Sync,
{
    reflect_into_with(api, cfg, readiness, flag, default_backoff())
}

#[must_use = "poll the stream or the store never fills"]
/// Reflect `api` into a [`Store`] and set `readiness[flag]` once the initial list completes.
///
/// Errors are retried with `backoff` and logged once per attempt at `warn` (with `kind` and
/// `attempt` fields); they still reach the stream so callers may count them. The flag is never
/// cleared again: after the first sync the store keeps serving through re-lists.
///
/// # Panics
/// If `flag` was not declared in [`Readiness::flags`]; also outside a Tokio runtime.
pub fn reflect_into_with<K, B>(
    api: Api<K>,
    cfg: watcher::Config,
    readiness: &Readiness,
    flag: &'static str,
    backoff: B,
) -> Watcher<K>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static,
    K::DynamicType: Eq + Hash + Clone + Default + Send + Sync,
    B: Backoff + Send + 'static,
{
    assert!(
        readiness.declared(flag),
        "readiness flag {flag:?} is not declared in Readiness::flags"
    );
    let kind = K::kind(&K::DynamicType::default()).into_owned();
    let (store, writer) = reflector::store();

    let task = {
        let store = store.clone();
        let readiness = readiness.clone();
        let kind = kind.clone();
        tokio::spawn(async move {
            if store.wait_until_ready().await.is_ok() {
                readiness.set(flag, true);
                tracing::info!(kind = %kind, flag, "watcher synced");
            }
        })
    };
    let guard = AbortOnDrop(task);

    let mut attempt: u32 = 0;
    let stream = watcher::watcher(api, cfg)
        .backoff(backoff)
        .reflect(writer)
        .map(move |item| {
            match &item {
                // `Init` precedes every list attempt, including the ones that fail.
                Ok(watcher::Event::Init) => {}
                Ok(_) => attempt = 0,
                Err(e) => {
                    attempt = attempt.saturating_add(1);
                    tracing::warn!(kind = %kind, attempt, error = %e, "watch failed; backing off");
                }
            }
            item
        });
    let stream: WatchStream<K> = Box::pin(Guarded {
        inner: Box::pin(stream),
        _guard: guard,
    });

    Watcher {
        store,
        stream,
        flag,
    }
}

/// Keeps the readiness task alive exactly as long as the stream.
struct Guarded<S> {
    inner: std::pin::Pin<Box<S>>,
    _guard: AbortOnDrop,
}

impl<S: Stream> Stream for Guarded<S> {
    type Item = S::Item;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
