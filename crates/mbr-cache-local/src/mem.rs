//! [`MemInvalidations`]: an in-process invalidation bus (feature `mem`).

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast;

use crate::{AnnounceError, Invalidations, Received};

#[derive(Debug, Default)]
struct Bus {
    namespaces: Mutex<HashMap<String, broadcast::Sender<Received>>>,
    drop_next: AtomicU32,
    fail_next: AtomicU32,
}

/// One node's handle on an in-process bus; every clone is another node on the same bus. Like
/// Postgres, a node receives its own announcements too.
#[derive(Debug, Clone, Default)]
pub struct MemInvalidations {
    bus: Arc<Bus>,
}

impl MemInvalidations {
    /// A new, empty bus.
    #[must_use]
    pub fn bus() -> Self {
        Self::default()
    }

    /// Two nodes on one new bus.
    #[must_use]
    pub fn pair() -> (Self, Self) {
        let a = Self::bus();
        (a.clone(), a)
    }

    fn sender(&self, namespace: &str) -> broadcast::Sender<Received> {
        self.bus
            .namespaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(namespace.to_owned())
            .or_insert_with(|| broadcast::channel(1024).0)
            .clone()
    }

    /// The next announcement is lost silently, as over a dropped connection.
    pub fn drop_next(&self) {
        self.bus.drop_next.fetch_add(1, Relaxed);
    }

    /// The next announcement fails with an error.
    pub fn fail_next(&self) {
        self.bus.fail_next.fetch_add(1, Relaxed);
    }

    /// Tell every subscriber that invalidations may have been missed.
    pub fn gap(&self) {
        let senders: Vec<_> = self
            .bus
            .namespaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for s in senders {
            let _ = s.send(Received::Gap);
        }
    }

    /// Deliver a raw payload, as if announced (for malformed-input tests).
    pub fn inject(&self, namespace: &str, payload: &str) {
        let _ = self
            .sender(namespace)
            .send(Received::Payload(payload.to_owned()));
    }
}

fn take(counter: &AtomicU32) -> bool {
    counter
        .try_update(Relaxed, Relaxed, |n| n.checked_sub(1))
        .is_ok()
}

impl Invalidations for MemInvalidations {
    fn announce(
        &self,
        namespace: &str,
        payload: String,
    ) -> impl Future<Output = Result<(), AnnounceError>> + Send {
        let result = if take(&self.bus.fail_next) {
            Err(AnnounceError::Transport(
                "MemInvalidations: scripted failure".to_owned(),
            ))
        } else {
            if !take(&self.bus.drop_next) {
                let _ = self.sender(namespace).send(Received::Payload(payload));
            }
            Ok(())
        };
        std::future::ready(result)
    }

    fn subscribe(
        &self,
        namespace: &str,
    ) -> impl Future<Output = Result<broadcast::Receiver<Received>, AnnounceError>> + Send {
        std::future::ready(Ok(self.sender(namespace).subscribe()))
    }
}
