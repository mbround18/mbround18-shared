//! How invalidations travel between replicas.

use std::future::Future;
use std::pin::Pin;

use tokio::sync::broadcast;

use crate::AnnounceError;

/// What a transport delivers to a cache.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Received {
    /// An invalidation payload, as announced (the cache parses and checks it).
    Payload(String),
    /// Invalidations may have been missed (a reconnect, a lagging receiver): clear.
    Gap,
}

/// Announces and receives invalidations. Every node, the announcer included, receives every
/// payload announced in a namespace it subscribed to.
pub trait Invalidations: Send + Sync + 'static {
    /// Send `payload` to every subscriber of `namespace`.
    fn announce(
        &self,
        namespace: &str,
        payload: String,
    ) -> impl Future<Output = Result<(), AnnounceError>> + Send;

    /// Receive `namespace`'s payloads, and gaps, from now on.
    fn subscribe(
        &self,
        namespace: &str,
    ) -> impl Future<Output = Result<broadcast::Receiver<Received>, AnnounceError>> + Send;
}

pub(crate) type Announcing<'a> =
    Pin<Box<dyn Future<Output = Result<(), AnnounceError>> + Send + 'a>>;

/// The object-safe half the cache keeps.
pub(crate) trait Announce: Send + Sync {
    fn announce_dyn<'a>(&'a self, namespace: &'a str, payload: String) -> Announcing<'a>;
}

impl<T: Invalidations> Announce for T {
    fn announce_dyn<'a>(&'a self, namespace: &'a str, payload: String) -> Announcing<'a> {
        Box::pin(self.announce(namespace, payload))
    }
}
