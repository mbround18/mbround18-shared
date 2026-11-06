//! The flag store: one `ArcSwap` snapshot, reloaded from ordered sources.

use std::any::Any;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use arc_swap::ArcSwap;
use serde_json::Value;
use tokio::sync::watch;

use crate::flags::{changed_fields, defaults, merge};
use crate::scope::ScopeOverrides;
use crate::source::{BoxSource, FlagsSource};
use crate::{Flags, FlagsError, Result};

/// Typed flags for one service. Reads are a lock-free [`ArcSwap`] load; reloads re-run every
/// source and swap the snapshot only when the whole load succeeds.
pub struct FlagStore<F: Flags> {
    current: ArcSwap<F>,
    state: Mutex<State>,
    tx: watch::Sender<Arc<F>>,
    sources: Vec<BoxSource>,
    overrides: Option<Box<dyn Any + Send + Sync>>,
    field_names: Vec<String>,
    reload_lock: tokio::sync::Mutex<()>,
    #[cfg(feature = "watch")]
    tasks: Mutex<Vec<tokio::task::AbortHandle>>,
}

struct State {
    json: Value,
    /// `source:kind` of the last failure, so a failure streak warns once.
    last_failure: Option<String>,
}

impl<F: Flags> std::fmt::Debug for FlagStore<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlagStore")
            .field("flags", &self.field_names)
            .field(
                "sources",
                &self.sources.iter().map(|s| s.name()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// Builds a [`FlagStore`]: add sources lowest precedence first, then [`finish`](Self::finish).
pub struct FlagStoreBuilder<F: Flags> {
    sources: Vec<BoxSource>,
    overrides: Option<Box<dyn Any + Send + Sync>>,
    _f: PhantomData<fn() -> F>,
}

impl<F: Flags> FlagStore<F> {
    /// Start a builder with no sources (every flag at its `Default`).
    #[must_use]
    pub fn builder() -> FlagStoreBuilder<F> {
        FlagStoreBuilder {
            sources: Vec::new(),
            overrides: None,
            _f: PhantomData,
        }
    }

    /// The current flags. One atomic load: no lock, no allocation.
    #[must_use]
    pub fn snapshot(&self) -> Arc<F> {
        self.current.load_full()
    }

    /// A receiver that sees every applied change, starting from the current snapshot.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Arc<F>> {
        self.tx.subscribe()
    }

    /// The flag names (top-level fields of `F`), sorted.
    #[must_use]
    pub fn field_names(&self) -> &[String] {
        &self.field_names
    }

    /// The flags as seen by `scope`: the current snapshot with the scope's overrides merged
    /// over it. Allocates; call it once per request, not in a loop. Returns the global
    /// snapshot when no overrides for `S` were registered.
    ///
    /// # Errors
    /// [`FlagsError::Deserialize`] when the overrides do not fit `F`.
    pub fn for_scope<S: 'static>(&self, scope: &S) -> Result<Arc<F>> {
        let snap = self.snapshot();
        let Some(o) = self
            .overrides
            .as_ref()
            .and_then(|o| o.downcast_ref::<Arc<dyn ScopeOverrides<F, S>>>())
        else {
            return Ok(snap);
        };
        let Some(partial) = o.overrides(scope) else {
            return Ok(snap);
        };
        let base =
            serde_json::to_value(&*snap).map_err(|source| FlagsError::Deserialize { source })?;
        let merged = merge(base, &[partial]);
        serde_json::from_value(merged)
            .map(Arc::new)
            .map_err(|source| FlagsError::Deserialize { source })
    }

    /// Re-read every source in order and apply the result. Returns the names of the flags that
    /// changed (empty when nothing did; subscribers are only woken on a change).
    ///
    /// # Errors
    /// The first source error, or [`FlagsError::Deserialize`]. The previous snapshot stays
    /// current and `flags.reload_failed` is logged (once per failure streak).
    pub async fn reload(&self) -> Result<Vec<String>> {
        let _one_at_a_time = self.reload_lock.lock().await;
        let mut partials = Vec::with_capacity(self.sources.len());
        for s in &self.sources {
            match s.load().await {
                Ok(p) => {
                    let unknown: Vec<&str> = p
                        .keys()
                        .filter(|k| !self.field_names.contains(k))
                        .map(String::as_str)
                        .collect();
                    if !unknown.is_empty() {
                        tracing::debug!(target: "mbr_flags", source = s.name(), keys = ?unknown, "flags.unknown_keys");
                    }
                    partials.push(p);
                }
                Err(e) => return Err(self.failed(s.name(), e)),
            }
        }
        let merged = merge(Value::Object(defaults::<F>()), &partials);
        let new: F = serde_json::from_value(merged)
            .map_err(|source| self.failed("merge", FlagsError::Deserialize { source }))?;
        let new_json = serde_json::to_value(&new)
            .map_err(|source| self.failed("merge", FlagsError::Deserialize { source }))?;

        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.last_failure = None;
        let changed = changed_fields(&st.json, &new_json);
        if !changed.is_empty() {
            st.json = new_json;
            drop(st);
            let new = Arc::new(new);
            self.current.store(Arc::clone(&new));
            self.tx.send_replace(new);
            tracing::info!(target: "mbr_flags", changed = ?changed, sources = self.sources.len(), "flags.reloaded");
        }
        Ok(changed)
    }

    fn failed(&self, source: &'static str, e: FlagsError) -> FlagsError {
        let key = format!("{source}:{}", e.kind());
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if st.last_failure.as_deref() != Some(key.as_str()) {
            let kind = e.kind();
            tracing::warn!(target: "mbr_flags", source, error.kind = kind, error = %e, "flags.reload_failed");
            st.last_failure = Some(key);
        }
        e
    }
}

impl<F: Flags> Drop for FlagStore<F> {
    fn drop(&mut self) {
        #[cfg(feature = "watch")]
        for t in self
            .tasks
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            t.abort();
        }
    }
}

impl<F: Flags> FlagStoreBuilder<F> {
    /// Add a source. Later sources win per flag; the usual order is
    /// `MemSource` → `FileSource` → `EnvSource`.
    #[must_use]
    pub fn source(mut self, source: impl FlagsSource) -> Self {
        self.sources.push(Box::new(source));
        self
    }

    /// Register per-scope overrides for [`FlagStore::for_scope`] with scope type `S`.
    #[must_use]
    pub fn scope_overrides<S: 'static>(mut self, overrides: impl ScopeOverrides<F, S>) -> Self {
        let o: Arc<dyn ScopeOverrides<F, S>> = Arc::new(overrides);
        self.overrides = Some(Box::new(o));
        self
    }

    /// Load every source once and build the store. With the `watch` feature, also spawns one
    /// reload task per source that reports changes (needs a Tokio runtime).
    ///
    /// # Errors
    /// The first load error: a service never starts on silent defaults.
    pub async fn finish(self) -> Result<Arc<FlagStore<F>>> {
        let initial = Arc::new(F::default());
        let mut field_names: Vec<String> = defaults::<F>().keys().cloned().collect();
        field_names.sort();
        let store = Arc::new(FlagStore {
            current: ArcSwap::new(Arc::clone(&initial)),
            state: Mutex::new(State {
                json: Value::Object(defaults::<F>()),
                last_failure: None,
            }),
            tx: watch::Sender::new(initial),
            sources: self.sources,
            overrides: self.overrides,
            field_names,
            reload_lock: tokio::sync::Mutex::new(()),
            #[cfg(feature = "watch")]
            tasks: Mutex::new(Vec::new()),
        });
        store.reload().await?;
        #[cfg(feature = "watch")]
        spawn_watchers(&store);
        Ok(store)
    }
}

#[cfg(feature = "watch")]
fn spawn_watchers<F: Flags>(store: &Arc<FlagStore<F>>) {
    use futures::StreamExt as _;

    let mut handles = Vec::new();
    for s in &store.sources {
        let Some(mut changes) = s.changes() else {
            continue;
        };
        let weak = Arc::downgrade(store);
        let task = tokio::spawn(async move {
            while changes.next().await.is_some() {
                let Some(store) = weak.upgrade() else { break };
                // Failures are logged by `reload`; the previous snapshot stays.
                let _ = store.reload().await;
            }
        });
        handles.push(task.abort_handle());
    }
    store
        .tasks
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(handles);
}
