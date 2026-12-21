//! Connecting a cache to a transport.

use std::sync::{Arc, Weak};

use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::metrics::CacheMetrics;
use crate::{AttachError, CacheKey, Invalidations, LocalCache, Received, wire};

/// Keeps a cache receiving other replicas' forgets. Dropping it stops receiving; the cache
/// keeps announcing.
#[must_use = "dropping the handle stops receiving invalidations"]
#[derive(Debug)]
pub struct AttachHandle {
    task: JoinHandle<()>,
}

impl Drop for AttachHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Announce this cache's forgets on `transport`, and apply every forget other replicas
/// announce. A gap in delivery (a reconnect, a lagging receiver) clears the cache.
///
/// # Errors
/// [`AttachError::NoSalt`] for a cache without a salt; [`AttachError::AlreadyAttached`];
/// [`AttachError::Subscribe`] when the transport can't subscribe.
pub async fn attach<K, V, T>(
    cache: &Arc<LocalCache<K, V>>,
    transport: T,
) -> Result<AttachHandle, AttachError>
where
    K: CacheKey + ?Sized + 'static,
    V: Clone + Send + 'static,
    T: Invalidations,
{
    if cache.salt.is_none() {
        return Err(AttachError::NoSalt);
    }
    let transport = Arc::new(transport);
    let mut rx = transport.subscribe(&cache.name).await?;
    cache
        .announcer
        .set(transport)
        .map_err(|_| AttachError::AlreadyAttached)?;
    let weak: Weak<LocalCache<K, V>> = Arc::downgrade(cache);
    let task = tokio::spawn(async move {
        loop {
            let received = rx.recv().await;
            let Some(cache) = weak.upgrade() else { return };
            match received {
                Ok(Received::Payload(payload)) => apply(&cache, &payload),
                Ok(Received::Gap) | Err(RecvError::Lagged(_)) => {
                    tracing::debug!(cache = %cache.name, kind = "gap", "cache.receive");
                    cache.clear();
                }
                Err(RecvError::Closed) => return,
            }
        }
    });
    Ok(AttachHandle { task })
}

fn apply<K: CacheKey + ?Sized, V: Clone>(cache: &LocalCache<K, V>, payload: &str) {
    match wire::decode(payload) {
        Some((namespace, digests)) if namespace == cache.name => {
            tracing::trace!(cache = %cache.name, kind = "forget", count = digests.len(), "cache.receive");
            for digest in digests {
                cache.forget_digest(digest, true);
            }
        }
        _ => {
            tracing::debug!(cache = %cache.name, kind = "bad", "cache.receive");
            CacheMetrics::bump(&cache.metrics.bad_payloads, 1);
        }
    }
}
