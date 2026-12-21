//! Per-topic fan-out over tokio broadcast channels.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast;

use crate::EventSink;

/// Routes each row to the subscribers of its topic. A subscriber that falls more than
/// `capacity` rows behind gets `RecvError::Lagged(n)` and carries on.
#[derive(Debug)]
pub struct TopicRouter<K, T> {
    capacity: usize,
    topics: Mutex<HashMap<K, broadcast::Sender<T>>>,
}

impl<K: Eq + Hash + Clone, T: Clone> TopicRouter<K, T> {
    /// A router whose topics buffer `capacity` rows per subscriber (at least 1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            topics: Mutex::new(HashMap::new()),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut HashMap<K, broadcast::Sender<T>>) -> R) -> R {
        f(&mut self.topics.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Receive the rows of `topic` from now on.
    pub fn subscribe(&self, topic: K) -> broadcast::Receiver<T> {
        self.with(|t| {
            t.entry(topic)
                .or_insert_with(|| broadcast::channel(self.capacity).0)
                .subscribe()
        })
    }

    /// Send `row` to `topic`'s subscribers; returns how many it reached.
    pub fn publish(&self, topic: &K, row: T) -> usize {
        self.with(|t| t.get(topic).map_or(0, |s| s.send(row).unwrap_or(0)))
    }

    /// Drop topics nobody listens to; returns how many went.
    pub fn reap(&self) -> usize {
        self.with(|t| {
            let before = t.len();
            t.retain(|_, s| s.receiver_count() > 0);
            before - t.len()
        })
    }

    /// Topics with a channel (some may have no subscribers until the next reap).
    #[must_use]
    pub fn active_topics(&self) -> usize {
        self.with(|t| t.len())
    }

    /// Subscribers of `topic`.
    #[must_use]
    pub fn subscriber_count(&self, topic: &K) -> usize {
        self.with(|t| t.get(topic).map_or(0, broadcast::Sender::receiver_count))
    }
}

/// An [`EventSink`] that routes each row by `topic(&row)`.
pub struct RouterSink<K, T, F> {
    router: Arc<TopicRouter<K, T>>,
    topic: F,
}

impl<K, T, F> RouterSink<K, T, F> {
    /// Route rows through `router` by `topic`.
    pub const fn new(router: Arc<TopicRouter<K, T>>, topic: F) -> Self {
        Self { router, topic }
    }
}

impl<K, T, F> std::fmt::Debug for RouterSink<K, T, F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouterSink").finish_non_exhaustive()
    }
}

impl<K, T, F> EventSink for RouterSink<K, T, F>
where
    K: Eq + Hash + Clone + Send + Sync + 'static,
    T: Clone + Send + 'static,
    F: Fn(&T) -> K + Send + Sync + 'static,
{
    type Row = T;

    fn publish(&self, row: T) -> usize {
        let topic = (self.topic)(&row);
        self.router.publish(&topic, row)
    }

    fn reap(&self) -> usize {
        self.router.reap()
    }
}
